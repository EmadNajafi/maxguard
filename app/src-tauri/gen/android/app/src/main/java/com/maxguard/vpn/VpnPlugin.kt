package com.maxguard.vpn

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.VpnService
import android.graphics.Color
import android.os.Build
import android.view.View
import androidx.core.view.WindowCompat
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class StartArgs {
    var socksPort: Int = 0
    var title: String = "MaxGuard"
    var text: String = ""
    var stopLabel: String = "Disconnect"
}

@InvokeArg
class BarArgs {
    var color: String = "#0d0f13"
    var light: Boolean = false
}

/** Called from Rust (src/android.rs). */
@TauriPlugin
class VpnPlugin(private val activity: Activity) : Plugin(activity) {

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

    @Command
    fun start(invoke: Invoke) {
        val a = invoke.parseArgs(StartArgs::class.java)
        MaxGuardVpnService.lastError = null
        val i = Intent(activity, MaxGuardVpnService::class.java)
            .setAction(MaxGuardVpnService.ACTION_START)
            .putExtra("socksPort", a.socksPort)
            .putExtra("title", a.title)
            .putExtra("text", a.text)
            .putExtra("stopLabel", a.stopLabel)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) activity.startForegroundService(i) else activity.startService(i)
        // The service starts asynchronously: wait briefly for it.
        Thread {
            var waited = 0
            while (!MaxGuardVpnService.running && MaxGuardVpnService.lastError == null && waited < 8000) {
                Thread.sleep(100); waited += 100
            }
            val r = JSObject().put("ok", MaxGuardVpnService.running)
            MaxGuardVpnService.lastError?.let { r.put("error", it) }
            if (!MaxGuardVpnService.running && MaxGuardVpnService.lastError == null) r.put("error", "VPN did not start")
            invoke.resolve(r)
        }.start()
    }

    @Command
    fun stop(invoke: Invoke) {
        if (MaxGuardVpnService.running) {
            activity.startService(Intent(activity, MaxGuardVpnService::class.java).setAction(MaxGuardVpnService.ACTION_STOP))
        }
        invoke.resolve(JSObject())
    }

    @Command
    fun status(invoke: Invoke) {
        invoke.resolve(JSObject().put("running", MaxGuardVpnService.running))
    }

    /** DNS servers of the current (non-VPN) network. */
    @Command
    fun networkInfo(invoke: Invoke) {
        val cm = activity.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        val dns = JSArray()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            cm.getLinkProperties(cm.activeNetwork)?.dnsServers?.forEach { dns.put(it.hostAddress) }
        }
        invoke.resolve(JSObject().put("dns", dns))
    }
}
