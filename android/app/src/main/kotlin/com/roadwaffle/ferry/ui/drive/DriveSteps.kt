package com.roadwaffle.ferry.ui.drive

import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.AppSignature
import com.roadwaffle.ferry.runtime.DriveFault

/**
 * Google's console pages the wizard opens (SPEC §8.5), in one table, because
 * they drift. The addresses are the ones of the iPhone app's `GoogleConsole`,
 * where the page of Google's documentation behind each is named; they and
 * `docs/guides/google-client-id.md` are changed together. Last read from Google's documentation
 * on 2026-12-27. None was opened signed in when this was written.
 */
enum class GooglePage(
    val address: String,
) {
    PERSONAL("https://console.cloud.google.com/auth/overview/personal"),
    NEW_PROJECT("https://console.cloud.google.com/projectcreate"),
    ENABLE_DRIVE("https://console.cloud.google.com/flows/enableapi?apiid=drive.googleapis.com"),
    BRANDING("https://console.developers.google.com/auth/branding"),
    SCOPES("https://console.developers.google.com/auth/scopes"),
    AUDIENCE("https://console.developers.google.com/auth/audience"),
    NEW_CLIENT("https://console.cloud.google.com/auth/clients/create"),
    CLIENTS("https://console.developers.google.com/auth/clients"),
}

/** Whose Drive the client is for, and what there is at Google already: this decides how much there is to do. */
enum class DriveRoute(
    @param:StringRes val title: Int,
    @param:StringRes val note: Int,
) {
    /** Google's Personal mode: one account, nothing to publish, nothing that expires. */
    JUST_ME(R.string.drive_route_mine, R.string.drive_route_mine_note),
    SEVERAL(R.string.drive_route_several, R.string.drive_route_several_note),

    /** There is a project from setting up an iPhone or iPad: only the client is missing. */
    HAS_PROJECT(R.string.drive_route_project, R.string.drive_route_project_note),
}

/** What the person puts into Google's forms and does not type. */
data class DriveCopy(
    @param:StringRes val label: Int,
    val value: String,
)

enum class DriveStepKind { PERSONAL_CLIENT, PROJECT, API, CONSENT, SCOPE, PUBLISH, CLIENT, SCHEME }

data class DriveStep(
    val kind: DriveStepKind,
    @param:StringRes val title: Int,
    val lines: List<Int>,
    val page: GooglePage,
    @param:StringRes val caution: Int? = null,
    val copies: List<DriveCopy> = emptyList(),
    /** The step registers the copy of Ferry on this phone, which Google allows once. */
    val registers: Boolean = false,
) {
    companion object {
        private const val SCOPE = "https://www.googleapis.com/auth/drive"

        fun of(
            route: DriveRoute,
            app: AppSignature,
        ): List<DriveStep> {
            val name = DriveCopy(R.string.drive_copy_name, "Ferry")
            val client =
                listOf(
                    DriveCopy(R.string.drive_copy_package, app.packageName),
                    DriveCopy(R.string.drive_copy_sha1, app.sha1),
                )
            val api =
                DriveStep(
                    DriveStepKind.API,
                    R.string.drive_step_api,
                    listOf(R.string.drive_step_api_1, R.string.drive_step_api_2),
                    GooglePage.ENABLE_DRIVE,
                )
            val make =
                DriveStep(
                    DriveStepKind.CLIENT,
                    R.string.drive_step_client,
                    listOf(
                        R.string.drive_step_client_type,
                        R.string.drive_step_client_fields,
                        R.string.drive_step_client_create,
                    ),
                    GooglePage.NEW_CLIENT,
                    copies = client,
                    registers = true,
                )
            val scheme =
                DriveStep(
                    DriveStepKind.SCHEME,
                    R.string.drive_step_scheme,
                    listOf(R.string.drive_step_scheme_1, R.string.drive_step_scheme_2, R.string.drive_step_scheme_3),
                    GooglePage.CLIENTS,
                    R.string.drive_step_scheme_caution,
                )
            return when (route) {
                DriveRoute.JUST_ME -> {
                    listOf(
                        DriveStep(
                            DriveStepKind.PERSONAL_CLIENT,
                            R.string.drive_step_client,
                            listOf(
                                R.string.drive_step_personal_1,
                                R.string.drive_step_personal_2,
                                R.string.drive_step_personal_3,
                                R.string.drive_step_client_fields,
                                R.string.drive_step_personal_5,
                            ),
                            GooglePage.PERSONAL,
                            R.string.drive_step_personal_caution,
                            client,
                            registers = true,
                        ),
                        scheme,
                        api,
                    )
                }

                DriveRoute.HAS_PROJECT -> {
                    listOf(make.copy(lines = listOf(R.string.drive_step_same_project) + make.lines), scheme)
                }

                DriveRoute.SEVERAL -> {
                    listOf(
                        DriveStep(
                            DriveStepKind.PROJECT,
                            R.string.drive_step_project,
                            listOf(R.string.drive_step_project_1, R.string.drive_step_project_2),
                            GooglePage.NEW_PROJECT,
                            copies = listOf(name),
                        ),
                        api,
                        DriveStep(
                            DriveStepKind.CONSENT,
                            R.string.drive_step_consent,
                            listOf(
                                R.string.drive_step_consent_1,
                                R.string.drive_step_consent_2,
                                R.string.drive_step_consent_3,
                                R.string.drive_step_consent_4,
                                R.string.drive_step_consent_5,
                            ),
                            GooglePage.BRANDING,
                            copies = listOf(name),
                        ),
                        DriveStep(
                            DriveStepKind.SCOPE,
                            R.string.drive_step_scope,
                            listOf(
                                R.string.drive_step_scope_1,
                                R.string.drive_step_scope_2,
                                R.string.drive_step_scope_3,
                            ),
                            GooglePage.SCOPES,
                            copies = listOf(DriveCopy(R.string.drive_copy_scope, SCOPE)),
                        ),
                        DriveStep(
                            DriveStepKind.PUBLISH,
                            R.string.drive_step_publish,
                            listOf(
                                R.string.drive_step_publish_1,
                                R.string.drive_step_publish_2,
                                R.string.drive_step_publish_3,
                            ),
                            GooglePage.AUDIENCE,
                            R.string.drive_step_publish_caution,
                        ),
                        make,
                        scheme,
                    )
                }
            }
        }
    }
}

/** Which step mends a fault, if one does. */
val DriveFault.step: DriveStepKind?
    get() =
        when (this) {
            DriveFault.API_OFF -> DriveStepKind.API
            DriveFault.WRONG_TYPE, DriveFault.UNKNOWN_CLIENT -> DriveStepKind.CLIENT
            DriveFault.EXPIRED -> DriveStepKind.PUBLISH
            else -> null
        }

/** The step of this way through that a kind means. The same thing has another name on another way. */
fun List<DriveStep>.meant(kind: DriveStepKind): DriveStep? =
    firstOrNull { it.kind == kind }
        ?: if (kind == DriveStepKind.CLIENT) firstOrNull { it.kind == DriveStepKind.PERSONAL_CLIENT } else null

/**
 * What Google's own pages say when they refuse before Ferry hears anything,
 * and what each means: shown when the person came back with no answer.
 */
enum class DriveRefusal(
    @param:StringRes val says: Int,
    @param:StringRes val means: Int,
    val step: DriveStepKind? = null,
) {
    SCHEME(R.string.drive_says_scheme, R.string.drive_means_scheme, DriveStepKind.SCHEME),
    TESTING(R.string.drive_says_testing, R.string.drive_means_testing, DriveStepKind.PUBLISH),
    TYPE(R.string.drive_says_type, R.string.drive_means_type, DriveStepKind.CLIENT),
    UNKNOWN(R.string.drive_says_unknown, R.string.drive_means_unknown, DriveStepKind.CLIENT),
    OWNER(R.string.drive_says_owner, R.string.drive_means_owner),
    UNVERIFIED(R.string.drive_says_unverified, R.string.drive_means_unverified),
}
