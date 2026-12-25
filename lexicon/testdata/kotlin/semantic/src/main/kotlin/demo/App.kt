package demo

import kotlinx.coroutines.Deferred

class App {
    fun work() {
        async { 1 }
        val d = async { 2 }
        d.await()
        runCatching { risky() }
        runCatching { risky() }.getOrThrow()
        fetch()
    }

    fun fetch(): Deferred<Int> = TODO()

    fun risky() { }

    fun handlers() {
        try { risky() } catch (e: Exception) { }
        val x = try { risky(); 1 } catch (e: Exception) { 0 }
        try { risky() } catch (_: Exception) { }
        try { risky() } catch (e: Exception) { throw e }
        try { risky() } catch (e: Exception) { logger.error("failed", e) }
        runCatching { risky() }.recover { 0 }
        cleanup()
    }

    fun cleanup() { }
}
