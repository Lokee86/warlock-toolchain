package demo

import kotlinx.coroutines.CoroutineScope

class Scopes(private val scope: CoroutineScope) {
    fun work(): Int = 1

    fun risky() { }

    fun recover() { }

    fun propagateThroughBranches(fatal: Boolean, other: Boolean) {
        try { risky() } catch (e: Exception) { if (fatal) { throw e } }
        try { risky() } catch (e: Exception) { if (fatal) { throw e } else { recover() } }
        try { risky() } catch (e: Exception) { if ((fatal || other)) { risky() } else { throw e } }
    }

    fun builders() {
        scope.async { work() }
        scope.async { work() }.await()
        val deferred = scope.async { work() }
        runCatching { work() }; work()
        deferred.toString()
    }

    fun load() = scope.async { work() }

    fun launch() {
        scope.async { work() }
    }
}
