package io.github.habibium.libredownloadmanager

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** Continues downloads after a restart of the device or an update. Only for [TransferService]; jobs are kept by the system. */
class RestartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val expected = intent.action == Intent.ACTION_BOOT_COMPLETED || intent.action == Intent.ACTION_MY_PACKAGE_REPLACED
        if (expected && App.of(context).preferences.hasUnfinished) TransferService.start(context)
    }
}
