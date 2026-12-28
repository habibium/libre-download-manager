package io.github.habibium.libredownloadmanager

import android.app.Notification
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Build
import androidx.compose.foundation.background
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** Downloads in the background from Android 14 on, and before if no service may start. */
class TransferJob : JobService() {
    private var work: Job? = null

    override fun onStartJob(parameters: JobParameters): Boolean {
        val app = App.of(this)
        val show = { notification: Notification ->
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                setNotification(parameters, Notifications.PROGRESS_ID, notification, JOB_END_NOTIFICATION_POLICY_REMOVE)
            }
        }
        show(app.background.currentNotification())
        work = app.scope.launch {
            app.background.run(show)
            jobFinished(parameters, false)
        }
        return true
    }

    override fun onStopJob(parameters: JobParameters): Boolean {
        work?.cancel()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
            parameters.stopReason == JobParameters.STOP_REASON_CONSTRAINT_CONNECTIVITY
        ) {
            App.of(this).background.showWaiting()
        }
        return true
    }

    /** The engine reconnects by itself. */
    override fun onNetworkChanged(parameters: JobParameters) = Unit

    companion object {
        private const val ID = 1

        /**
         * [byUser] for a job without a time limit, which Android refuses if the user has nothing to do with it at the
         * moment. False before Android 14, which knows no such jobs.
         */
        fun schedule(context: Context, unmetered: Boolean, byUser: Boolean): Boolean {
            val scheduler = context.getSystemService(JobScheduler::class.java)
            // Without the demand for a validated network, which a server at home does not need.
            val network = NetworkRequest.Builder()
                .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                .removeCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
            if (unmetered) network.addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
            val job = JobInfo.Builder(ID, ComponentName(context, TransferJob::class.java))
                .setRequiredNetwork(network.build())
                .setPersisted(true)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) job.setUserInitiated(byUser) else if (byUser) return false
            return scheduler.schedule(job.build()) == JobScheduler.RESULT_SUCCESS
        }
    }
}
