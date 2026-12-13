package com.cooldog.flomo

import android.app.Application
import android.content.ComponentCallbacks2
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import com.cooldog.flomo.data.AppPrefs
import com.cooldog.flomo.data.CoolDogRepository
import com.cooldog.flomo.data.KeystoreTokenStore
import com.cooldog.flomo.data.SyncCoordinator

class CoolDogApp : Application() {
    lateinit var tokenStore: KeystoreTokenStore
        private set
    lateinit var prefs: AppPrefs
        private set
    lateinit var repository: CoolDogRepository
        private set
    lateinit var syncCoordinator: SyncCoordinator
        private set

    override fun onCreate() {
        super.onCreate()
        tokenStore = KeystoreTokenStore(this)
        prefs = AppPrefs(this, tokenStore)
        repository = CoolDogRepository(this, prefs)
        syncCoordinator = SyncCoordinator(this, repository, prefs)
        syncCoordinator.start()

        ProcessLifecycleOwner.get().lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) {
                syncCoordinator.onAppForegrounded()
            }

            override fun onStop(owner: LifecycleOwner) {
                syncCoordinator.onAppBackgrounded()
            }
        })
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (level >= ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN && ::repository.isInitialized) {
            repository.clearMemoryCache()
        }
    }
}
