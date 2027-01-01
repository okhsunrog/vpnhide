package dev.okhsunrog.vpnhide.hook

import android.app.PendingIntent
import android.net.ConnectivityManager
import android.net.Network
import de.robv.android.xposed.XposedHelpers

/** Feed detached agents through the platform dispatchers for actual worker registrations. */
internal class FrameworkNetworkDispatchFixture(
    serviceClass: Class<*>,
) {
    private val callback =
        serviceClass.declaredMethods
            .single {
                it.name == "callCallbackForRequest" && it.parameterTypes.getOrNull(1)?.simpleName == "NetworkAgentInfo"
            }.apply { isAccessible = true }
    private val pending =
        serviceClass.declaredMethods
            .single {
                it.name == "sendPendingIntentForRequest" && it.parameterTypes.getOrNull(1)?.simpleName == "NetworkAgentInfo"
            }.apply { isAccessible = true }
    private val agent =
        callback.parameterTypes[1]
            .constructors
            .mapNotNull { constructor ->
                // Some Connectivity builds strip InnerClass annotations. The
                // binary name of ConnectivityService$Dependencies stays stable.
                val signature = constructor.parameterTypes.map { it.name.substringAfterLast('.') }
                fixtureAgentLayout(signature)?.let { constructor to it }
            }.single()
    private val available = XposedHelpers.getStaticIntField(ConnectivityManager::class.java, "CALLBACK_AVAILABLE")
    private val lost = XposedHelpers.getStaticIntField(ConnectivityManager::class.java, "CALLBACK_LOST")

    fun registration(
        requestInfo: Any,
        worker: FixtureWorker,
    ): Registration? {
        val request = XposedHelpers.callMethod(requestInfo, "getNetworkRequestForCallback") ?: return null
        val kind = XposedHelpers.getObjectField(request, "type").toString()
        val intent = XposedHelpers.getObjectField(requestInfo, "mPendingIntent") as? PendingIntent
        if (intent != null) {
            if (intent.creatorUid != worker.uid || XposedHelpers.getBooleanField(requestInfo, "mPendingIntentSent")) return null
            val mode =
                when (kind) {
                    "LISTEN" -> FixturePendingRegistration.LISTEN
                    "REQUEST" -> FixturePendingRegistration.REQUEST
                    else -> return null
                }
            return Registration.Broadcast(mode)
        }
        val mode =
            when (kind) {
                "LISTEN" -> FixtureCallbackRegistration.LISTEN
                "TRACK_DEFAULT" -> FixtureCallbackRegistration.DEFAULT
                "REQUEST" -> FixtureCallbackRegistration.REQUEST
                else -> return null
            }
        return Registration.Callback(mode)
    }

    fun send(
        instance: Any,
        requestInfo: Any,
        registration: Registration,
        vpn: Any?,
        ordinary: Any,
        stillAuthorized: () -> Boolean,
    ) {
        when (registration) {
            is Registration.Callback -> {
                if (vpn != null && stillAuthorized()) callback.invoke(instance, requestInfo, vpn, available, 0)
                if (vpn != null && stillAuthorized()) callback.invoke(instance, requestInfo, vpn, lost, 0)
                if (stillAuthorized()) callback.invoke(instance, requestInfo, ordinary, available, 0)
            }

            is Registration.Broadcast -> {
                if (vpn != null && stillAuthorized()) pending.invoke(instance, requestInfo, vpn, available)
                if (stillAuthorized() && !XposedHelpers.getBooleanField(requestInfo, "mPendingIntentSent")) {
                    pending.invoke(instance, requestInfo, ordinary, available)
                }
            }
        }
    }

    @Suppress("DEPRECATION") // NetworkAgentInfo still takes the platform's legacy NetworkInfo.
    fun detachedAgent(
        instance: Any,
        network: Network,
        objects: FrameworkFixtureObjects,
        uid: Int,
    ): Any {
        val (constructor, layout) = agent
        val info = if (network == objects.vpn) objects.vpnInfo else objects.ordinaryInfo
        val arguments =
            buildList<Any?> {
                add(null)
                add(network)
                add(objects.copyInfo(info))
                add(objects.properties(network))
                add(objects.capabilities(network))
                if (layout.localConfig) add(null)
                add(buildArgument("NetworkScore"))
                add(XposedHelpers.getObjectField(instance, "mContext"))
                add(XposedHelpers.getObjectField(instance, "mHandler"))
                add(buildArgument("NetworkAgentConfig"))
                add(instance)
                add(XposedHelpers.getObjectField(instance, "mNetd"))
                add(XposedHelpers.getObjectField(instance, "mDnsResolver"))
                add(0)
                add(uid)
                if (layout.appSpecific) add(false)
                add(0)
                add(XposedHelpers.getObjectField(instance, "mQosCallbackTracker"))
                add(XposedHelpers.getObjectField(instance, "mDeps"))
            }
        return constructor.newInstance(*arguments.toTypedArray())
    }

    private fun buildArgument(name: String): Any {
        val type = agent.first.parameterTypes.single { it.simpleName == name }
        val builder = type.declaredClasses.single { it.simpleName == "Builder" }
        return XposedHelpers.callMethod(XposedHelpers.newInstance(builder), "build")
    }

    sealed interface Registration {
        data class Callback(
            val kind: FixtureCallbackRegistration,
        ) : Registration

        data class Broadcast(
            val kind: FixturePendingRegistration,
        ) : Registration
    }
}

internal fun fixtureRequestOwnedBy(
    requestInfo: Any,
    worker: FixtureWorker,
): Boolean =
    fixtureRequestField(requestInfo, "mUid", "uid") == worker.uid &&
        fixtureRequestField(requestInfo, "mPid", "pid") == worker.pid

private fun fixtureRequestField(
    instance: Any,
    vararg names: String,
): Int? = names.firstNotNullOfOrNull { runCatching { XposedHelpers.getIntField(instance, it) }.getOrNull() }

// The Connectivity module can update independently of the platform SDK.
// Only accept complete signatures with known argument order.
internal enum class FixtureAgentLayout(
    val localConfig: Boolean,
    val appSpecific: Boolean,
) {
    BASE(false, false),
    LOCAL_NETWORK(true, false),
    APP_SPECIFIC(true, true),
    ;

    val parameters =
        buildList {
            addAll(listOf("INetworkAgent", "Network", "NetworkInfo", "LinkProperties", "NetworkCapabilities"))
            if (localConfig) add("LocalNetworkConfig")
            addAll(listOf("NetworkScore", "Context", "Handler", "NetworkAgentConfig", "ConnectivityService"))
            addAll(listOf("INetd", "IDnsResolver", "int", "int"))
            if (appSpecific) add("boolean")
            addAll(listOf("int", "QosCallbackTracker", "ConnectivityService\$Dependencies"))
        }
}

internal fun fixtureAgentLayout(parameters: List<String>): FixtureAgentLayout? =
    FixtureAgentLayout.entries.singleOrNull { it.parameters == parameters }
