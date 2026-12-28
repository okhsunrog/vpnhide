//! Permission restrictions in the ordinary Android process. A denied path
//! lookup is independent of a successful stat or directory listing elsewhere.
use crate::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidPathDenials {
    pub lookups: Vec<FilesystemCheck>,
    pub listings: Vec<SysInterfaceCheck>,
}

impl AndroidPathDenials {
    pub fn is_empty(&self) -> bool {
        self.lookups.is_empty() && self.listings.is_empty()
    }

    pub(crate) fn observe(
        spec: &NativeFixtureSpec,
        samples: [&NativeMeasurement; 5],
        twin: &NativeTwinControl<'_>,
    ) -> Self {
        if !spec.valid() || !samples.iter().all(|m| m.bounded()) {
            return Self::default();
        }
        let [negative, start, app, end, cleanup] = samples;
        let roots = [
            (negative, spec, false),
            (start, spec, true),
            (end, spec, true),
            (cleanup, spec, false),
            (twin.root_start, twin.spec, true),
            (twin.root_end, twin.spec, true),
            (twin.cleanup, twin.spec, false),
        ];
        // Never use a syscall to replace missing libc evidence. For an
        // Android restriction the two observations have to agree.
        let lookup_denied = |key: FilesystemCheck| {
            roots.iter().all(|(sample, _, present)| {
                lookup(sample, key).is_some_and(|v| {
                    v.fixture.value() == Some(present) && v.ordinary.value() == Some(&true)
                })
            }) && lookup_blocked(twin.protected, key, false)
                && lookup_blocked(app, key, key.actor == NativeReadActor::Libc)
        };
        let listing_denied = |key: SysInterfaceCheck| {
            roots.iter().all(|(sample, fixture, present)| {
                listing(sample, key)
                    .and_then(Sample::value)
                    .is_some_and(|names| {
                        names.contains(&fixture.interface.name) == *present
                            && names.contains(&fixture.ordinary.interface.name)
                    })
            }) && [app, twin.protected].into_iter().all(|sample| {
                // Neither readdir nor fcntl failures qualify as a denied open.
                matches!(
                    listing(sample, key),
                    Some(Sample::Error(ProbeError::FilePermissionDenied(
                        FileReadDenial {
                            stage: FileReadStage::Open,
                            errno: 1 | 13,
                        }
                    )))
                )
            })
        };
        let mut result = Self::default();
        for surface in SysInterfaceSurface::ALL {
            let listing = |actor| SysInterfaceCheck { actor, surface };
            if NativeReadActor::ALL
                .into_iter()
                .map(listing)
                .all(listing_denied)
            {
                result.listings.push(listing(NativeReadActor::Libc));
            }
            for vector in FilesystemVector::ALL {
                let lookup = |actor| FilesystemCheck {
                    actor,
                    surface,
                    vector,
                };
                if NativeReadActor::ALL
                    .into_iter()
                    .map(lookup)
                    .all(lookup_denied)
                {
                    result.lookups.push(lookup(NativeReadActor::Libc));
                }
            }
        }
        result
    }
}

fn listing(sample: &NativeMeasurement, key: SysInterfaceCheck) -> Option<&Sample<Vec<String>>> {
    sample.sys_interfaces.as_ref()?.sample(key)
}

fn lookup(sample: &NativeMeasurement, key: FilesystemCheck) -> Option<&FilesystemObservation> {
    sample.filesystem.as_ref()?.get(key)
}

fn lookup_blocked(sample: &NativeMeasurement, key: FilesystemCheck, may_be_absent: bool) -> bool {
    let denied = |s: &Sample<bool>| matches!(s, Sample::Error(ProbeError::Errno(1 | 13)));
    lookup(sample, key).is_some_and(|v| {
        // Only the app's libc lookup of the VPN may already report ENOENT.
        denied(&v.ordinary)
            && (denied(&v.fixture) || (may_be_absent && v.fixture == Sample::Value(false)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_denial_retains_the_rpc_53_error_tag() {
        let wire = serde_json::json!({"proc_permission_denied":{"stage":"open","errno":13}});
        let denial: ProbeError = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(
            denial,
            ProbeError::FilePermissionDenied(FileReadDenial {
                stage: FileReadStage::Open,
                errno: 13,
            })
        );
        assert_eq!(serde_json::to_value(denial).unwrap(), wire);
    }

    fn root(sample: &NativeMeasurement, name: Option<&str>) -> NativeMeasurement {
        let mut value = sample.clone();
        value.filesystem = Some(FilesystemMeasurement {
            entries: FilesystemCheck::required()
                .into_iter()
                .map(|check| FilesystemObservation {
                    check,
                    fixture: Sample::Value(name.is_some()),
                    ordinary: Sample::Value(true),
                })
                .collect(),
        });
        let names = std::iter::once("lo")
            .chain(name)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        value.sys_interfaces = Some(SysInterfaceMeasurement {
            entries: SysInterfaceCheck::required()
                .into_iter()
                .map(|check| SysInterfaceObservation {
                    check,
                    names: Sample::Value(names.clone()),
                })
                .collect(),
        });
        value
    }

    #[test]
    fn mixed_paths_require_matching_independent_denials_and_live_root_controls() {
        let (spec, absent, present) = crate::native_pair::tests::fixture();
        let mut twin = spec.clone();
        twin.session = NativeFixtureSpec::twin_session(spec.session);
        twin.interface.index += 1;
        twin.interface.name = NativeFixtureSpec::generated_name(twin.session, true);
        let negative = root(&absent, None);
        let active = root(&present, Some(&spec.interface.name));
        let ordinary = root(&present, Some(&twin.interface.name));
        let mut denied = negative.clone();
        for item in &mut denied.filesystem.as_mut().unwrap().entries {
            item.fixture = Sample::Error(ProbeError::Errno(13));
            item.ordinary = item.fixture.clone();
        }
        for item in &mut denied.sys_interfaces.as_mut().unwrap().entries {
            item.names = Sample::Error(ProbeError::FilePermissionDenied(FileReadDenial {
                stage: FileReadStage::Open,
                errno: 13,
            }));
        }
        let mut app = denied.clone();
        for item in &mut app.filesystem.as_mut().unwrap().entries {
            if item.check.actor == NativeReadActor::Libc {
                item.fixture = Sample::Value(false);
            }
        }
        let evaluate = |worker, control, end, collector| {
            evaluate_twin_native_fixture(
                &spec,
                [&negative, &active, worker, end, &negative],
                NativeTwinControl {
                    collector,
                    spec: &twin,
                    root_start: &ordinary,
                    protected: control,
                    root_end: &ordinary,
                    cleanup: &negative,
                },
            )
        };
        use NativeCollector::{AndroidWorker, CoreWorker};
        let result = evaluate(&app, &denied, &active, AndroidWorker);
        assert_eq!(result.android_paths.lookups.len(), 9);
        assert_eq!(result.android_paths.listings.len(), 3);
        assert!(
            evaluate(&app, &denied, &active, CoreWorker)
                .android_paths
                .is_empty()
        );
        assert!(
            evaluate(&app, &denied, &negative, AndroidWorker)
                .android_paths
                .is_empty()
        );
        let mut bad = denied.clone();
        bad.sys_interfaces.as_mut().unwrap().entries[0].names =
            Sample::Error(ProbeError::Errno(13));
        bad.filesystem.as_mut().unwrap().entries[0].ordinary = Sample::Error(ProbeError::Timeout);
        let partial = evaluate(&app, &bad, &active, AndroidWorker);
        assert_eq!(partial.android_paths.lookups.len(), 8);
        assert_eq!(partial.android_paths.listings.len(), 2);
        let mut visible = app.clone();
        visible.filesystem.as_mut().unwrap().entries[0].fixture = Sample::Value(true);
        let exposed = evaluate(&visible, &denied, &active, AndroidWorker);
        assert_eq!(exposed.android_paths.lookups.len(), 8);
        assert_eq!(exposed.filesystem.leaked.len(), 1);
    }
}
