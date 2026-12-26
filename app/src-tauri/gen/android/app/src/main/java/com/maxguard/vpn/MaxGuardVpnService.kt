package com.maxguard.vpn

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.VpnService
import android.os.Build
import android.os.ParcelFileDescriptor
import android.util.Log
import java.io.File

/**
 * The VPN: every app's traffic enters the tunnel and hev-socks5-tunnel sends
 * it to sing-box's local SOCKS port. This app (and so the cores it runs) is
 * left outside the tunnel, so the cores reach the servers directly.
 */
class MaxGuardVpnService : VpnService() {
    companion object {
        const val ACTION_START = "com.maxguard.vpn.START"
        const val ACTION_STOP = "com.maxguard.vpn.STOP"
        private const val CHANNEL = "vpn"
        private const val NOTE_ID = 1
        private const val ALERT_ID = 2
        private const val ALERTS = "alerts"
        private const val TAG = "MaxGuardVpn"

        @Volatile var running = false
            private set
        @Volatile var lastError: String? = null
        /** False once the app canceled: a start still on its way must not open the VPN. */
        @Volatile var wanted = false

        /** A notification of its own, for when the connection is gone. */
        fun alert(c: Context, title: String, text: String) {
            val nm = c.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                nm.createNotificationChannel(NotificationChannel(ALERTS, "MaxGuard", NotificationManager.IMPORTANCE_HIGH))
            }
            val open = PendingIntent.getActivity(
                c, 0, c.packageManager.getLaunchIntentForPackage(c.packageName),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
            )
            val nb = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) Notification.Builder(c, ALERTS) else @Suppress("DEPRECATION") Notification.Builder(c)
            nm.notify(
                ALERT_ID,
                nb.setContentTitle(title).setContentText(text).setStyle(Notification.BigTextStyle().bigText(text))
                    .setSmallIcon(android.R.drawable.ic_dialog_alert).setContentIntent(open).setAutoCancel(true).build()
            )
        }
    }

    private var tun: ParcelFileDescriptor? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_START -> start(intent)
            ACTION_STOP -> stopVpn()
        }
        return START_NOT_STICKY
    }

    private fun start(intent: Intent) {
        val port = intent.getIntExtra("socksPort", 0)
        val title = intent.getStringExtra("title") ?: "MaxGuard"
        val text = intent.getStringExtra("text") ?: ""
        val stopLabel = intent.getStringExtra("stopLabel") ?: "Disconnect"
        showNotification(title, text, stopLabel)
        if (running) stopTunnel()
        if (!wanted) return stopVpn()
        (getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager).cancel(ALERT_ID)
        try {
            val b = Builder()
                .setSession("MaxGuard")
                .setMtu(8500)
                .addAddress("172.19.0.1", 30)
                .addAddress("fdfe:dcba:9876::1", 126)
                .addRoute("0.0.0.0", 0)
                .addRoute("::", 0)
                .addDnsServer("172.19.0.2")
            b.addDisallowedApplication(packageName)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) b.setMetered(false)
            val fd = b.establish() ?: throw IllegalStateException("VPN permission missing")
            tun = fd
            val cfg = File(cacheDir, "tunnel.yml")
            cfg.writeText(
                """
                tunnel:
                  mtu: 8500
                  ipv4: 172.19.0.1
                  ipv6: 'fdfe:dcba:9876::1'
                socks5:
                  port: $port
                  address: 127.0.0.1
                  udp: 'udp'
                misc:
                  task-stack-size: 81920
                  log-level: warn
                  # Quiet connections wait for notifications: keep them an hour
                  # (the default, 5 minutes, delays messages).
                  tcp-read-write-timeout: 3600000
                """.trimIndent() + "\n"
            )
            if (!TProxyService.TProxyStartService(cfg.absolutePath, fd.fd)) {
                throw IllegalStateException("tunnel failed to start")
            }
            running = true
            lastError = null
            if (!wanted) stopVpn()
        } catch (e: Exception) {
            Log.e(TAG, "start failed", e)
            lastError = e.message ?: e.toString()
            stopVpn()
        }
    }

    private fun stopTunnel() {
        running = false
        try { TProxyService.TProxyStopService() } catch (_: Throwable) {}
        try { tun?.close() } catch (_: Throwable) {}
        tun = null
    }

    private fun stopVpn() {
        stopTunnel()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) stopForeground(STOP_FOREGROUND_REMOVE) else @Suppress("DEPRECATION") stopForeground(true)
        stopSelf()
    }

    /** Android or another VPN app took the VPN away. */
    override fun onRevoke() {
        stopVpn()
    }

    override fun onDestroy() {
        stopTunnel()
        super.onDestroy()
    }

    private fun showNotification(title: String, text: String, stopLabel: String) {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            nm.createNotificationChannel(NotificationChannel(CHANNEL, "VPN", NotificationManager.IMPORTANCE_LOW))
        }
        val pfl = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val open = PendingIntent.getActivity(this, 0, packageManager.getLaunchIntentForPackage(packageName), pfl)
        val stop = PendingIntent.getService(this, 1, Intent(this, MaxGuardVpnService::class.java).setAction(ACTION_STOP), pfl)
        val nb = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) Notification.Builder(this, CHANNEL) else @Suppress("DEPRECATION") Notification.Builder(this)
        val n = nb.setContentTitle(title)
            .setContentText(text)
            .setSmallIcon(android.R.drawable.ic_lock_lock)
            .setContentIntent(open)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(null, stopLabel, stop).build())
            .build()
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(NOTE_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        } else {
            startForeground(NOTE_ID, n)
        }
    }
}
