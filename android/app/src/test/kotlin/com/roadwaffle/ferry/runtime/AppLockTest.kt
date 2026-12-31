package com.roadwaffle.ferry.runtime

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** When Ferry locks, what opens it, and what only the PIN changes (SPEC §14.3), over the core's own PIN. */
class AppLockTest : CoreFixture() {
    private class Hand : Owner {
        var answer = OwnerAnswer.YES
        var finger = true
        var passcode = true
        var known = false
        val asked = mutableListOf<Boolean>()

        override fun hasBiometrics() = finger

        override fun hasPasscode() = passcode

        override fun isTrusted() = known

        override fun trust() {
            known = true
        }

        override suspend fun ask(
            title: Int,
            passcode: Boolean,
        ): OwnerAnswer {
            asked += passcode
            return if (passcode && !this.passcode) OwnerAnswer.UNAVAILABLE else answer
        }
    }

    private val hand = Hand()
    private var now = 1_000L

    private fun lock() = AppLock(core, scope, hand, clock = { now }, visible = { true })

    private suspend fun begun() = lock().also { it.begin() }

    private suspend fun on(after: Long = 0) =
        begun().also {
            assertEquals(LockChange.Done, it.turn(true))
            it.applyAfter(after)
        }

    private suspend fun withPin(after: Long = 0) = on(after).also { assertEquals(LockChange.Done, it.adopt(PIN)) }

    private fun AppLock.away(seconds: Long) {
        left()
        now += seconds * 1000
        returned()
    }

    private val AppLock.seen get() = state.value

    @Test
    fun `off, nothing locks and nobody is asked`() =
        runBlocking {
            val lock = begun()
            assertTrue(lock.seen.open)
            lock.away(100_000)
            assertTrue(lock.seen.open)
            assertFalse(core.isAppLocked())
            assertTrue(hand.asked.isEmpty())
        }

    @Test
    fun `nothing is open before the lock is decided`() = assertFalse(lock().seen.open)

    @Test
    fun `at once it locks as Ferry is left, and the core hears of it`() =
        runBlocking {
            val lock = on()
            lock.left()
            assertTrue(lock.seen.locked)
            assertTrue(core.isAppLocked())
            lock.returned()
            lock.unlock()
            assertTrue(lock.seen.open)
            assertFalse(core.isAppLocked())
        }

    @Test
    fun `after a time away it locks, and before that it does not`() =
        runBlocking {
            val lock = on(after = 60)
            lock.away(59)
            assertTrue(lock.seen.open)
            lock.away(60)
            assertTrue(lock.seen.locked)
        }

    @Test
    fun `a Ferry that locks starts locked`() =
        runBlocking {
            on(after = 900)
            val again = begun()
            assertTrue(again.seen.locked)
            assertEquals(900L, again.seen.after)
        }

    @Test
    fun `refused, it stays locked and says so, and put away it says nothing`() =
        runBlocking {
            val lock = on()
            lock.left()
            hand.answer = OwnerAnswer.CANCELLED
            lock.unlock()
            assertNull(lock.seen.problem)
            hand.answer = OwnerAnswer.REFUSED
            lock.unlock()
            assertEquals(LockProblem.Refused, lock.seen.problem)
            assertTrue(lock.seen.locked)
        }

    @Test
    fun `it cannot be switched on or off by somebody else, or with nothing to ask for`() =
        runBlocking {
            val lock = begun()
            hand.answer = OwnerAnswer.REFUSED
            assertEquals(LockChange.Refused, lock.turn(true))
            hand.passcode = false
            assertEquals(LockChange.NoPasscode, lock.turn(true))
            assertFalse(lock.seen.enabled)
        }

    @Test
    fun `a phone without a passcode any more holds nobody out`() =
        runBlocking {
            val lock = on()
            lock.left()
            lock.giveUp()
            assertTrue("not while there is a passcode", lock.seen.locked)
            hand.passcode = false
            lock.unlock()
            assertEquals(LockProblem.NoPasscode, lock.seen.problem)
            lock.giveUp()
            assertTrue(lock.seen.open)
            assertFalse(begun().seen.enabled)
        }

    @Test
    fun `with a PIN the passcode is never asked for`() =
        runBlocking {
            val lock = withPin()
            lock.left()
            hand.asked.clear()
            lock.unlock()
            assertEquals(listOf(false), hand.asked)
            assertTrue(lock.seen.open)
        }

    @Test
    fun `a finger added since is not trusted until the PIN is typed`() =
        runBlocking {
            val lock = withPin()
            hand.known = false
            lock.away(1)
            assertTrue(lock.seen.changed)
            hand.asked.clear()
            lock.unlock()
            assertTrue(lock.seen.locked)
            assertTrue(hand.asked.isEmpty())
            assertEquals(LockChange.Done, lock.enter(PIN))
            assertTrue(lock.seen.open)
            assertFalse(lock.seen.changed)
        }

    @Test
    fun `five wrong tries and then a wait, which closing Ferry does not shorten`() =
        runBlocking {
            val lock = withPin()
            lock.left()
            val left = (1..5).map { (lock.enter("000000") as LockChange.WrongPin).left }
            assertEquals(listOf(4, 3, 2, 1, null), left)
            assertNotNull(lock.seen.waitUntil)
            lock.enter(PIN)
            assertTrue("a try in the wait is not looked at", lock.seen.locked)
            val again = begun()
            assertTrue(again.seen.locked)
            assertNotNull(again.seen.waitUntil)
        }

    @Test
    fun `a finger the PIN has vouched for ends the wait`() =
        runBlocking {
            val lock = withPin()
            lock.left()
            repeat(5) { lock.enter("000000") }
            lock.unlock()
            assertTrue(lock.seen.open)
            assertNull(core.pinState().waitUntilMs)
        }

    @Test
    fun `only the PIN changes the lock`() =
        runBlocking {
            val lock = withPin()
            assertEquals(LockChange.Refused, lock.turn(false))
            assertTrue(lock.change(PinChange.SwitchOff, "000000") is LockChange.WrongPin)
            assertTrue(lock.seen.enabled)
            assertEquals(LockChange.Done, lock.change(PinChange.NewPin("654321"), PIN))
            assertTrue(lock.check(PIN) is LockChange.WrongPin)
            assertEquals(LockChange.Done, lock.change(PinChange.SwitchOff, "654321"))
            assertFalse(lock.seen.enabled)
            assertFalse(core.pinState().isSet)
        }

    @Test
    fun `back to the passcode takes the PIN away and leaves the lock on`() =
        runBlocking {
            val lock = withPin()
            assertEquals(LockChange.Done, lock.change(PinChange.UsePasscode, PIN))
            assertTrue(lock.seen.enabled)
            assertFalse(lock.seen.pin)
            assertFalse(core.pinState().isSet)
        }

    @Test
    fun `a PIN that is gone leaves the passcode, and says so once`() =
        runBlocking {
            withPin()
            coreSecrets.names.filter { it.startsWith("app.pin") }.forEach { coreSecrets.delete(it) }
            val again = begun()
            assertTrue(again.seen.locked)
            assertFalse(again.seen.pin)
            assertEquals(LockProblem.PinMissing, again.seen.problem)
            assertNull(begun().seen.problem)
        }

    @Test
    fun `a PIN kept with the lock off is removed, and one Ferry had no time to note holds`() =
        runBlocking {
            core.setPin(null, PIN)
            begun()
            assertFalse(core.pinState().isSet)
            on()
            core.setPin(null, PIN)
            assertTrue(begun().seen.pin)
        }

    private companion object {
        const val PIN = "246810"
    }
}
