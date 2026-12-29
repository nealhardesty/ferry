package com.roadwaffle.ferry.ui.drive

import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.AppSignature
import com.roadwaffle.ferry.runtime.CoreFixture
import com.roadwaffle.ferry.runtime.DriveFault
import com.roadwaffle.ferry.runtime.DriveSignIns
import com.roadwaffle.ferry.runtime.GoogleClientId
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.time.Duration.Companion.seconds

class DriveWizardTest : CoreFixture() {
    private val client = "123456789012-made_up_for_tests.apps.googleusercontent.com"
    private val app = AppSignature("com.example.ferry", "AA:BB", isRelease = false)
    private val secrets = MemorySecrets()
    private val ticks =
        object : DriveTicks {
            override var route: String? = null
            override var done: Set<String> = emptySet()
        }

    private fun wizard() = DriveWizardModel(DriveSignIns(core, secrets, scope, app.packageName), app, ticks)

    @Test
    fun `every way has the client, its switch and what to paste`() {
        DriveRoute.entries.forEach { route ->
            val steps = DriveStep.of(route, app)
            val make = steps.meant(DriveStepKind.CLIENT)!!
            assertEquals(listOf("com.example.ferry", "AA:BB"), make.copies.map { it.value })
            assertTrue(make.registers)
            // The switch is set on a client that is there.
            assertTrue(steps.indexOf(make) < steps.indexOfFirst { it.kind == DriveStepKind.SCHEME })
            assertTrue(steps.map { it.kind }.let { it.size == it.toSet().size })
            assertTrue(steps.all { it.page.address.startsWith("https://console.") })
        }
        assertEquals(2, DriveStep.of(DriveRoute.HAS_PROJECT, app).size)
    }

    @Test
    fun `coming back ticks the step, and the ticks outlive the screen`() {
        val model = wizard()
        assertEquals(DriveStepKind.PERSONAL_CLIENT, model.state.value.current)
        model.cameBack()
        assertTrue(
            model.state.value.done
                .isEmpty(),
        )
        model.leaving(DriveStepKind.PERSONAL_CLIENT)
        model.cameBack()
        assertEquals(DriveStepKind.SCHEME, model.state.value.current)
        assertEquals(setOf(DriveStepKind.PERSONAL_CLIENT), wizard().state.value.done)
        model.tick(DriveStepKind.PERSONAL_CLIENT, false)
        assertEquals(DriveStepKind.PERSONAL_CLIENT, model.state.value.current)

        // What two ways share stays ticked.
        model.tick(DriveStepKind.API, true)
        model.choose(DriveRoute.SEVERAL)
        assertEquals(setOf(DriveStepKind.API), model.state.value.done)
        assertEquals(DriveStepKind.PROJECT, model.state.value.current)
    }

    @Test
    fun `an ID is kept sealed until the next visit, and one for an iPhone is not taken`() =
        runBlocking {
            val model = wizard()
            model.take(GoogleClientId.read("com.googleusercontent.apps.123456789012-made_up_for_tests"))
            assertEquals(R.string.drive_for_iphone, model.state.value.refused)
            assertNull(model.state.value.id)
            model.take(GoogleClientId.read("nothing"))
            assertEquals(R.string.drive_nothing_pasted, model.state.value.refused)
            model.type("  $client ")
            model.typed()
            assertEquals(
                client,
                model.state.value.id
                    ?.value,
            )
            assertNull(model.state.value.refused)
            withTimeout(30.seconds) { while (secrets.get("app.google-client") == null) kotlinx.coroutines.delay(10) }
            val next = wizard()
            assertEquals(client, withTimeout(30.seconds) { next.state.first { it.id != null } }.id?.value)
        }

    @Test
    fun `a fault leads to its step on every way`() {
        DriveRoute.entries.forEach { route ->
            val steps = DriveStep.of(route, app)
            assertTrue(steps.meant(DriveFault.WRONG_TYPE.step!!)!!.registers)
        }
        assertNull(DriveStep.of(DriveRoute.JUST_ME, app).meant(DriveStepKind.PUBLISH))
    }
}
