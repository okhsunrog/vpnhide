//! SIOCGIFCONF has two forms. A null buffer asks how many bytes the
//! caller needs. With a buffer, Linux silently truncates to whole records.
use super::{get_errno, is_vpn_iface_bytes, set_errno};
use core::{ffi::c_int, mem::MaybeUninit, ptr, slice};
use libc::{ifconf, ifreq};

const RECORD: usize = size_of::<ifreq>();

fn request(buf: *mut ifreq, bytes: c_int) -> ifconf {
    let mut req: ifconf = unsafe { core::mem::zeroed() };
    req.ifc_len = bytes;
    req.ifc_ifcu.ifcu_req = buf;
    req
}

fn records(bytes: c_int) -> Result<usize, c_int> {
    let bytes = usize::try_from(bytes).map_err(|_| libc::EIO)?;
    if !bytes.is_multiple_of(RECORD) {
        return Err(libc::EIO);
    }
    Ok(bytes / RECORD)
}

/// # Safety
/// `call` is the original ioctl for this socket and request. On success the
/// caller owns the returned ifconf and any buffer the kernel wrote.
pub(super) unsafe fn query(arg: *mut ifconf, mut call: impl FnMut(*mut ifconf) -> c_int) -> c_int {
    // Let the kernel check the caller's pointers before accessing them.
    let rc = call(arg);
    if rc != 0 || arg.is_null() {
        return rc;
    }
    let saved = get_errno();
    let raw = unsafe { arg.read_unaligned() };
    let visible = unsafe { visible_count(raw, &mut call) };
    // A failed size probe must not publish the unfiltered byte count.
    let len = visible.unwrap_or(0) * RECORD;
    unsafe { (&raw mut (*arg).ifc_len).write_unaligned(len as c_int) };
    set_errno(visible.err().unwrap_or(saved));
    if visible.is_ok() { 0 } else { -1 }
}

/// # Safety
/// `raw` is a successful response from `call`. The original ioctl writes
/// whole records into the supplied storage and returns the number of bytes.
unsafe fn visible_count(
    raw: ifconf,
    call: &mut impl FnMut(*mut ifconf) -> c_int,
) -> Result<usize, c_int> {
    let slots = records(raw.ifc_len)?;
    if slots == 0 {
        return Ok(0);
    }
    let out = unsafe { raw.ifc_ifcu.ifcu_req };
    let total = if out.is_null() {
        slots
    } else {
        let kept = unsafe { copy_visible(out, slots, out, slots) };
        if kept == slots {
            return Ok(kept);
        }
        // A hidden row may have displaced an ordinary one beyond the
        // caller's last slot. Refill only if the kernel truncated the list.
        let mut size = request(ptr::null_mut(), 0);
        if call(&mut size) != 0 || size.ifc_len <= raw.ifc_len {
            return Ok(kept);
        }
        records(size.ifc_len)?
    };

    // Count IPv4 records, not interfaces. Leave one spare slot so that
    // growth between reads cannot silently truncate the private snapshot.
    let mut local = [MaybeUninit::<ifreq>::uninit(); 32];
    let capacity = (total + 1).max(local.len());
    let bytes = c_int::try_from(capacity * RECORD).map_err(|_| libc::EOVERFLOW)?;
    let mut heap = Vec::<ifreq>::new();
    let buf = if capacity == local.len() {
        local.as_mut_ptr().cast::<ifreq>()
    } else {
        heap.try_reserve_exact(capacity).map_err(|_| libc::ENOMEM)?;
        heap.as_mut_ptr()
    };
    let mut req = request(buf, bytes);
    if call(&mut req) != 0 {
        return Err(get_errno());
    }
    let count = records(req.ifc_len)?;
    if count >= capacity {
        return Err(libc::EAGAIN);
    }
    Ok(unsafe { copy_visible(buf, count, out, slots) })
}

/// # Safety
/// `src` contains `count` complete records. `out` is null for a size
/// probe, or holds `slots` writable records, in place or disjoint.
/// A C byte buffer need not be aligned for Rust ifreq references.
unsafe fn copy_visible(src: *const ifreq, count: usize, out: *mut ifreq, slots: usize) -> usize {
    let out = out.cast::<u8>();
    let mut kept = 0;
    for i in 0..count {
        let row = unsafe { src.cast::<u8>().add(i * RECORD) };
        let name = unsafe { slice::from_raw_parts(row, libc::IFNAMSIZ) };
        if is_vpn_iface_bytes(name) {
            continue;
        }
        if !out.is_null() {
            if kept == slots {
                break;
            }
            let dest = unsafe { out.add(kept * RECORD) };
            if !ptr::eq(dest, row) {
                unsafe { ptr::copy_nonoverlapping(row, dest, RECORD) };
            }
        }
        kept += 1;
    }
    if !out.is_null() && kept < slots {
        unsafe { ptr::write_bytes(out.add(kept * RECORD), 0, (slots - kept) * RECORD) };
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::{ifconf, query, request};
    use crate::hooks::{get_errno, set_errno};
    const RECORD: i32 = size_of::<libc::ifreq>() as i32;

    // Linux returns all IPv4 records for a null buffer, and silently
    // truncates to whole records for a short non-null buffer.
    fn reply(req: *mut ifconf, rows: &[libc::ifreq]) -> i32 {
        let req = unsafe { &mut *req };
        let mut count = rows.len();
        let dst = unsafe { req.ifc_ifcu.ifcu_req };
        if !dst.is_null() {
            count = count.min((req.ifc_len / RECORD) as usize);
            unsafe { dst.copy_from_nonoverlapping(rows.as_ptr(), count) };
        }
        req.ifc_len = count as i32 * RECORD;
        0
    }

    #[test]
    fn size_probe_counts_visible_addresses_including_aliases() {
        let rows = [
            named_ifreq(b"tun0"),
            named_ifreq(b"eth0"),
            named_ifreq(b"tun0"),
            named_ifreq(b"eth0"),
            named_ifreq(b"wlan0"),
        ];
        let mut size = request(core::ptr::null_mut(), 0);
        assert_eq!(unsafe { query(&mut size, |p| reply(p, &rows)) }, 0);
        assert_eq!(size.ifc_len, 3 * RECORD);
        assert!(unsafe { size.ifc_ifcu.ifcu_req }.is_null());
    }

    #[test]
    fn exact_and_short_buffers_keep_later_ordinary_rows() {
        let rows = [
            named_ifreq(b"tun0"),
            named_ifreq(b"eth0"),
            named_ifreq(b"wlan0"),
        ];
        for count in [1, 2] {
            let mut dst = [named_ifreq(b"untouched"); 3];
            let mut req = request(dst.as_mut_ptr(), count * RECORD);
            assert_eq!(unsafe { query(&mut req, |p| reply(p, &rows)) }, 0);
            assert_eq!(req.ifc_len, count * RECORD);
            assert_eq!(name(&dst[0]), b"eth0");
            if count == 2 {
                assert_eq!(name(&dst[1]), b"wlan0");
            }
            assert_eq!(name(&dst[count as usize]), b"untouched");
        }
    }

    #[test]
    fn size_and_exact_read_agree_for_empty_hidden_and_large_lists() {
        let mut large = vec![named_ifreq(b"tun1"); 40];
        large.extend([named_ifreq(b"eth0"), named_ifreq(b"eth0")]);
        for (rows, expected) in [
            (vec![], 0),
            (vec![named_ifreq(b"wg0")], 0),
            (vec![named_ifreq(b"wlan0")], 1),
            (large, 2),
        ] {
            let mut req = request(core::ptr::null_mut(), 123);
            set_errno(libc::EBUSY);
            assert_eq!(unsafe { query(&mut req, |p| reply(p, &rows)) }, 0);
            assert_eq!(req.ifc_len, expected * RECORD);
            assert_eq!(get_errno(), libc::EBUSY);
            let mut out = [named_ifreq(b"guard"); 3];
            req.ifc_ifcu.ifcu_req = out.as_mut_ptr();
            assert_eq!(unsafe { query(&mut req, |p| reply(p, &rows)) }, 0);
            assert_eq!(req.ifc_len, expected * RECORD);
            assert_eq!(name(&out[expected as usize]), b"guard");
        }
    }

    #[test]
    fn failures_never_turn_into_successful_size_probes() {
        let mut req = request(core::ptr::null_mut(), 0);
        let reply_error = |p: *mut ifconf| {
            if unsafe { (*p).ifc_ifcu.ifcu_req }.is_null() {
                return reply(p, &[named_ifreq(b"tun0")]);
            }
            set_errno(libc::EINTR);
            -1
        };
        assert_eq!(unsafe { query(&mut req, reply_error) }, -1);
        assert_eq!(get_errno(), libc::EINTR);
        assert_eq!(req.ifc_len, 0);

        // The caller's request is never dereferenced after a kernel error.
        let invalid = core::ptr::dangling_mut::<ifconf>();
        assert_eq!(
            unsafe {
                query(invalid, |_| {
                    set_errno(libc::EFAULT);
                    -1
                })
            },
            -1
        );
        assert_eq!(get_errno(), libc::EFAULT);
    }

    #[test]
    fn growth_that_fills_the_private_buffer_is_not_a_complete_list() {
        let mut req = request(core::ptr::null_mut(), 0);
        let rows = [named_ifreq(b"eth0"); 64];
        let mut calls = 0;
        let rc = unsafe {
            query(&mut req, |p| {
                calls += 1;
                reply(p, if calls == 1 { &rows[..1] } else { &rows })
            })
        };
        assert_eq!(rc, -1);
        assert_eq!(get_errno(), libc::EAGAIN);
        assert_eq!(req.ifc_len, 0);
    }

    fn named_ifreq(name: &[u8]) -> libc::ifreq {
        assert!(name.len() < libc::IFNAMSIZ);
        let mut entry = unsafe { core::mem::zeroed::<libc::ifreq>() };
        unsafe {
            core::ptr::copy_nonoverlapping(
                name.as_ptr(),
                entry.ifr_name.as_mut_ptr().cast::<u8>(),
                name.len(),
            );
        }
        entry
    }

    fn name(entry: &libc::ifreq) -> &[u8] {
        let bytes = unsafe {
            core::slice::from_raw_parts(entry.ifr_name.as_ptr().cast::<u8>(), entry.ifr_name.len())
        };
        &bytes[..bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len())]
    }

    #[test]
    fn compaction_clears_only_the_removed_kernel_output() {
        let mut entries = [
            named_ifreq(b"eth0"),
            named_ifreq(b"tun0"),
            named_ifreq(b"wlan0"),
            named_ifreq(b"caller-owned"),
        ];
        let entry_size = core::mem::size_of::<libc::ifreq>();
        let rows = entries[..3].to_vec();
        let mut conf = request(entries.as_mut_ptr(), (3 * entry_size) as i32);
        assert_eq!(unsafe { query(&mut conf, |p| reply(p, &rows)) }, 0);

        assert_eq!(conf.ifc_len, (2 * entry_size) as libc::c_int);
        assert_eq!(name(&entries[0]), b"eth0");
        assert_eq!(name(&entries[1]), b"wlan0");
        assert!(
            unsafe {
                core::slice::from_raw_parts(
                    (&entries[2] as *const libc::ifreq).cast::<u8>(),
                    entry_size,
                )
            }
            .iter()
            .all(|b| *b == 0)
        );
        assert_eq!(name(&entries[3]), b"caller-owned");
    }
}
