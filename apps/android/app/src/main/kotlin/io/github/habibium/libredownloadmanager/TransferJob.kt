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
import androidx.annotation.RequiresApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** Downloads in the background from Android 14 on. */
@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
class TransferJob : JobService() {
    private var work: Job? = null

    override fun onStartJob(parameters: JobParameters): Boolean {
        val app = App.of(this)
        val show = { notification: Notification ->
            setNotification(
                parameters,
                Notifications.PROGRESS_ID,
                notification,
                JOB_END_NOTIFICATION_POLICY_REMOVE,
            )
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
        if (parameters.stopReason == JobParameters.STOP_REASON_CONSTRAINT_CONNECTIVITY) {
            App.of(this).background.showWaiting()
        }
        return true
    }

    /** The engine reconnects by itself. */
    override fun onNetworkChanged(parameters: JobParameters) = Unit

    companion object {
        private const val ID = 1

        fun schedule(context: Context, unmetered: Boolean): Boolean {
            val scheduler = context.getSystemService(JobScheduler::class.java)
            // Without the demand for a validated network, which a server at home does not need.
            val network = NetworkRequest.Builder()
                .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                .removeCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
            if (unmetered) network.addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
            val job = JobInfo.Builder(ID, ComponentName(context, TransferJob::class.java))
                .setRequiredNetwork(network.build())
                .setPersisted(true)
            // Refused if the user has nothing to do with it at the moment. Then a job with a time limit has to do.
            return scheduler.schedule(job.setUserInitiated(true).build()) == JobScheduler.RESULT_SUCCESS ||
                scheduler.schedule(job.setUserInitiated(false).build()) == JobScheduler.RESULT_SUCCESS
        }
    }
}
