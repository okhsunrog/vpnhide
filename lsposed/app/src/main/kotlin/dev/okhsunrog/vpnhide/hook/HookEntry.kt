package dev.okhsunrog.vpnhide.hook

import android.os.Process
import de.robv.android.xposed.IXposedHookLoadPackage
import de.robv.android.xposed.callbacks.XC_LoadPackage

/** LSPosed also loads a module in its own app. Keep that entry cheap. */
class HookEntry : IXposedHookLoadPackage {
    private val hooks by lazy { SystemServerHooks() }

    override fun handleLoadPackage(lpparam: XC_LoadPackage.LoadPackageParam) {
        if (lpparam.processName != "android" && Process.myUid() != 1000) return
        hooks.handleLoadPackage(lpparam)
    }
}
