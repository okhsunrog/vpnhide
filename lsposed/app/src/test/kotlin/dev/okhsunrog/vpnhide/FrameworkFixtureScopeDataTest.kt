package dev.okhsunrog.vpnhide

import dev.okhsunrog.vpnhide.hook.FixtureAgentLayout
import dev.okhsunrog.vpnhide.hook.FixtureAuthorityDecoder
import dev.okhsunrog.vpnhide.hook.FixtureDispatchRegistry
import dev.okhsunrog.vpnhide.hook.FixtureEvidenceLedger
import dev.okhsunrog.vpnhide.hook.FixtureInvocation
import dev.okhsunrog.vpnhide.hook.FixtureInvocationScope
import dev.okhsunrog.vpnhide.hook.FixtureLegacyBaseline
import dev.okhsunrog.vpnhide.hook.FixturePhase
import dev.okhsunrog.vpnhide.hook.FixtureTransaction
import dev.okhsunrog.vpnhide.hook.fixtureAgentLayout
import dev.okhsunrog.vpnhide.hook.parseFixtureAuthority
import org.junit.Assert.*
import org.junit.Test
import java.io.File

class FrameworkFixtureScopeDataTest {
    private val golden = File("../../fixtures/diagnostics/framework-envelope.json").readText()

    @Test fun `network agent construction follows the installed Connectivity signature`() {
        val common = "INetworkAgent Network NetworkInfo LinkProperties NetworkCapabilities"
        val dispatch = "NetworkScore Context Handler NetworkAgentConfig ConnectivityService INetd IDnsResolver int int"
        val tail = "int QosCallbackTracker ConnectivityService\$Dependencies"
        val base = "$common $dispatch $tail"
        val local = "$common LocalNetworkConfig $dispatch $tail"
        val specific = "$common LocalNetworkConfig $dispatch boolean $tail"
        assertEquals(FixtureAgentLayout.BASE, fixtureAgentLayout(base.split(' ')))
        assertEquals(FixtureAgentLayout.LOCAL_NETWORK, fixtureAgentLayout(local.split(' ')))
        assertEquals(FixtureAgentLayout.APP_SPECIFIC, fixtureAgentLayout(specific.split(' ')))
        assertNull(fixtureAgentLayout(base.replace("Context Handler", "Handler Context").split(' ')))
        assertNull(fixtureAgentLayout("$common $dispatch boolean $tail".split(' ')))
        assertNull(fixtureAgentLayout("$specific int".split(' ')))
        assertNull(fixtureAgentLayout(local.replace("ConnectivityService\$", "Vendor\$").split(' ')))
    }

    @Test fun `only identical framework input shares parsing and the lease never extends`() {
        val decoder = FixtureAuthorityDecoder()
        val prepared = requireNotNull(decoder.decode(golden))
        val same = requireNotNull(decoder.decode(String(golden.toCharArray())))
        assertSame(prepared, same)
        assertFalse(same.permits(same.worker, same.boot, same.hookHash, same.expiry))
        assertNull(decoder.decode(golden.replace("10123", "00000")))
        val newWorker = requireNotNull(decoder.decode(golden.replace("10123", "10124")))
        assertEquals(10124, newWorker.worker.uid)
        assertFalse(newWorker.permits(prepared.worker, prepared.boot, prepared.hookHash, 1))
        val raw = golden.replace("\"generation\": 0", "\"generation\": 1").replace("\"prepared\"", "\"raw\"")
        assertEquals(FixturePhase.RAW, decoder.decode(raw)?.phase)
        assertNull(decoder.decode(raw.dropLast(2)))
        assertEquals(prepared, decoder.decode(golden))
    }

    @Test fun `new Binder invocation clears only its scenario evidence and duplicate calls stay ambiguous`() {
        val ledger = FixtureEvidenceLedger()
        ledger.begin(FixtureTransaction.LEGACY_TYPE, 10)
        ledger.record("legacy_type_source")
        ledger.record("legacy_type_normalized")
        ledger.begin(FixtureTransaction.LEGACY_ENUM, 20)
        val baseline = FixtureLegacyBaseline(LegacyOrdinaryInfo(1, "a".repeat(64), true), 2)
        ledger.record("legacy_enumeration_source", baseline)
        ledger.record("legacy_enumeration_normalized")
        ledger.begin(FixtureTransaction.LEGACY_ENUM, 20)
        assertEquals(1, ledger.legacyTypeCalls)
        assertEquals(2, ledger.legacyEnumerationCalls)
        assertEquals(setOf("legacy_type_source", "legacy_type_normalized"), ledger.flags)
        assertNull(ledger.legacyBaseline)
        repeat(10) { ledger.begin(FixtureTransaction.LEGACY_ENUM, 20) }
        assertEquals(2, ledger.legacyEnumerationCalls)
    }

    @Test fun `repeat enumeration publishes its latest baseline independently of existing flags`() {
        val ledger =
            FixtureEvidenceLedger()
        val first =
            FixtureLegacyBaseline(
                LegacyOrdinaryInfo(1, "a".repeat(64), true),
                2,
            )
        val second = first.copy(ordinary = first.ordinary.copy(count = 2, sha256 = "b".repeat(64)), count = 3)
        val published = mutableListOf<FixtureLegacyBaseline?>()
        for (baseline in listOf(first, second, second)) {
            if (ledger.record("legacy_enumeration_source", baseline)) published += ledger.legacyBaseline
        }
        assertEquals(listOf(first, second, second), published)
        assertEquals(setOf("legacy_enumeration_source"), ledger.flags)
        assertTrue(ledger.record("legacy_enumeration_normalized"))
        assertFalse(ledger.record("legacy_enumeration_normalized"))
    }

    @Test fun `shared envelope binds exact process code boot and lease`() {
        val env = requireNotNull(parseFixtureAuthority(golden))
        assertEquals(FixturePhase.PREPARED, env.phase)
        assertEquals("com.android.settings", env.objects.packageVisibility)
        val withoutPackages = requireNotNull(parseFixtureAuthority(golden.replace("\"com.android.settings\"", "null")))
        assertNull(withoutPackages.objects.packageVisibility)
        assertTrue(env.permits(env.worker, env.boot, env.hookHash, 1))
        assertFalse(env.permits(env.worker.copy(pid = 445), env.boot, env.hookHash, 1))
        assertFalse(env.permits(env.worker.copy(startTicks = 1235), env.boot, env.hookHash, 1))
        assertFalse(env.permits(env.worker, env.boot, "d".repeat(64), 1))
        assertFalse(env.permits(env.worker, env.boot, env.hookHash, 25000))
        assertFalse(env.permits(env.worker, env.boot, env.hookHash, -1))
    }

    @Test fun `active network acknowledgement cannot inherit replacement from an earlier call`() {
        val ledger = FixtureEvidenceLedger()
        ledger.begin(FixtureTransaction.ACTIVE_NETWORK, 100)
        ledger.recordActiveSource(20)
        ledger.recordActiveReplacement()
        assertTrue(ledger.snapshot().activeNetwork.replaced)
        ledger.begin(FixtureTransaction.ACTIVE_NETWORK, 200)
        ledger.recordActiveReplacement()
        val latest = ledger.snapshot().activeNetwork
        assertEquals(2, latest.calls)
        assertEquals(200L, latest.startedNs)
        assertNull(latest.originalHandle)
        assertFalse(latest.replaced)
    }

    @Test fun `malformed numeric phase extra key and fixture bounds deny authorization`() {
        for (bad in listOf(
            golden.replace("10123", "10123.0"),
            golden.replace("10123", "\"10123\""),
            golden.replace("\"prepared\"", "\"raw\""),
            golden.replace("1610612737", "2147483648"),
            golden.replace("\"version\": 8", "\"extra\": true, \"version\": 8"),
            golden.replace("\"version\": 8", "\"version\": 7"),
            golden.replace("\"vpn_transport_info\": true", "\"vpn_transport_info\": \"true\""),
            golden.replace("com.android.settings", "com/android/settings"),
        )) {
            assertNull(parseFixtureAuthority(bad))
        }
    }

    @Test fun `nested untrusted entry cannot inherit scope and unwind restores caller`() {
        val scope = FixtureInvocationScope()
        val invocation = FixtureInvocation(requireNotNull(parseFixtureAuthority(golden)), FixtureTransaction.NETWORKS)
        val outer = scope.enter(invocation)
        try {
            val nested = scope.enter(null)
            try {
                assertNull(scope.get())
            } finally {
                scope.restore(nested)
            }
            assertEquals(invocation, scope.get())
        } finally {
            scope.restore(outer)
        }
        assertNull(scope.get())
    }

    open class Stub {
        fun dispatch() = Unit
    }

    class FirstReceiver : Stub()

    class SecondReceiver : Stub()

    @Test fun `inherited dispatch is hooked once even through distinct receiver classes`() {
        val registry = FixtureDispatchRegistry()
        assertTrue(registry.claim(FirstReceiver::class.java.getMethod("dispatch")))
        assertFalse(registry.claim(SecondReceiver::class.java.getMethod("dispatch")))
    }
}
