package dev.okhsunrog.vpnhide.hook

import android.os.IBinder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test
import java.net.URLClassLoader

class CallbackRequestDataTest {
    class Registration {
        @JvmField val active = "internal"

        val networkRequestForCallback get() = "original"
    }

    class NewerRegistration {
        @JvmField var listener: IBinder.FrozenStateChangeCallback? = null

        val networkRequestForCallback get() = "original"
    }

    private open class Legacy(
        val request: Any,
    )

    private class Inherited : Legacy("inherited")

    private fun read(info: Any) =
        resolveCallbackRequest<String>(info) { owner, method ->
            owner.javaClass.getDeclaredMethod(method).invoke(owner)
        }

    @Test
    fun originalRegistrationWinsOverTheCurrentRequest() {
        assertEquals("original", read(Registration()))
    }

    @Test
    fun anUnresolvableBinderFieldCannotBreakCallbackDispatch() {
        val type = NewerRegistration::class.java
        // Load just the test class without the SDK that supplied its field type.
        val classes = requireNotNull(requireNotNull(type.protectionDomain).codeSource).location
        URLClassLoader(arrayOf(classes), null).use { loader ->
            val info = loader.loadClass(type.name).getDeclaredConstructor().newInstance()
            assertThrows(NoClassDefFoundError::class.java) { info.javaClass.declaredFields }
            assertEquals("original", read(info))
            assertNull(resolveCallbackRequest<String>(info) { _, _ -> throw NoSuchMethodError() })
        }
    }

    @Test
    fun legacyFieldsListsAndSuperclassesRemainReadable() {
        assertEquals("direct", read(Legacy("direct")))
        assertEquals("listed", read(Legacy(listOf(42, "listed"))))
        assertEquals("inherited", read(Inherited()))
        assertNull(read(Legacy(emptyList<String>())))
        assertNull(read(Any()))
    }
}
