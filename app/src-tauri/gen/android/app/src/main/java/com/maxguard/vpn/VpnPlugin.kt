package com.maxguard.vpn

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.net.VpnService
import android.graphics.Color
import android.os.Build
import android.view.View
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.WindowCompat
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import app.tauri.plugin.PluginManager

@InvokeArg
class BarArgs {
    var color: String = "#0d0f13"
    var light: Boolean = false
}

/** The calls from Rust (src/android.rs) that need a screen; see VpnBridge for
 *  the others. */
@TauriPlugin
class VpnPlugin(private val firstActivity: Activity) : Plugin(firstActivity) {
    init { VpnBridge.init(firstActivity) }

    /** The screen of now; a new one is made when the app is opened again
     *  after it was swiped away while connected. */
    private val activity: Activity get() = PluginManager.activity ?: firstActivity

    override fun onResume(activity: AppCompatActivity) = VpnBridge.onShown(activity)
    override fun onStop(activity: AppCompatActivity) = VpnBridge.onHidden(activity)

    private fun granted(v: Boolean) = JSObject().put("granted", v)

    /** Shows Android's VPN consent dialog when this app isn't allowed yet. */
    @Command
    fun prepare(invoke: Invoke) {
        if (Build.VERSION.SDK_INT >= 33 &&
            activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 7)
        }
        val intent = VpnService.prepare(activity)
        if (intent == null) invoke.resolve(granted(true)) else startActivityForResult(invoke, intent, "onPrepared")
    }

    @ActivityCallback
    fun onPrepared(invoke: Invoke, result: ActivityResult) {
        invoke.resolve(granted(result.resultCode == Activity.RESULT_OK))
    }

    @Command
    fun setBarColor(invoke: Invoke) {
        val a = invoke.parseArgs(BarArgs::class.java)
        activity.runOnUiThread {
            try {
                activity.findViewById<View>(android.R.id.content).setBackgroundColor(Color.parseColor(a.color))
                val c = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
                c.isAppearanceLightStatusBars = a.light
                c.isAppearanceLightNavigationBars = a.light
            } catch (_: Exception) {}
        }
        invoke.resolve(JSObject())
    }
}
