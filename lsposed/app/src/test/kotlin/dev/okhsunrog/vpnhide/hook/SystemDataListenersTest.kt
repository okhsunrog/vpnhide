package dev.okhsunrog.vpnhide.hook

import org.junit.Assert.assertEquals
import org.junit.Test

class SystemDataListenersTest {
    @Test
    fun allSubscribersReceiveTheirOwnEventsAfterTheLastSubscription() {
        val received = mutableListOf<String>()
        val listeners = SystemDataListeners { throw AssertionError(it) }
        for (index in 0..2) {
            listeners.add(0x80) { received.add("$index:$it") }
        }
        listeners.add(0x200) { received.add("fixture:$it") }
        listeners.dispatch(0x80, "vpnhide_config.json")
        assertEquals(
            listOf("0:vpnhide_config.json", "1:vpnhide_config.json", "2:vpnhide_config.json"),
            received,
        )
        listeners.dispatch(0x200, "vpnhide-diagnostic-framework.json")
        assertEquals("fixture:vpnhide-diagnostic-framework.json", received.last())
    }

    @Test
    fun aFailingSubscriberCannotDiscardLaterCallbacksAndPollingNotifiesAllMasks() {
        val failures = mutableListOf<Throwable>()
        val received = mutableListOf<String>()
        val listeners = SystemDataListeners { failures.add(it) }
        listeners.add(0x80) { error("failed callback") }
        listeners.add(0x80) { received.add("config:$it") }
        listeners.add(0x200) { received.add("fixture:$it") }
        listeners.dispatch(0xfff, "changed")
        assertEquals(1, failures.size)
        assertEquals(listOf("config:changed", "fixture:changed"), received)
    }
}
