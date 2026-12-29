package com.roadwaffle.ferry.runtime

import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.asFerry

/**
 * What went wrong with a Google sign-in, told apart as far as Google tells
 * it apart (SPEC §8.5): the same table as the iPhone app's `DriveSignInFault`.
 * Google's own error names come inside the core's error message.
 *
 * When Google refuses on its own page, Ferry hears nothing; the wizard then
 * lists what those pages say (`DriveRefusal`).
 */
enum class DriveFault(
    @param:StringRes val headline: Int,
    @param:StringRes val advice: Int,
    private vararg val names: String,
) {
    API_OFF(
        R.string.drive_fault_api,
        R.string.drive_fault_api_advice,
        "accessnotconfigured",
        "service_disabled",
        "has not been used in project",
    ),
    NOT_THE_OWNER(R.string.drive_fault_owner, R.string.drive_fault_owner_advice, "client_user_mismatch"),
    ORGANIZATION(R.string.drive_fault_org, R.string.drive_fault_org_advice, "org_internal"),
    POLICY(R.string.drive_fault_policy, R.string.drive_fault_policy_advice, "admin_policy_enforced"),
    UNKNOWN_CLIENT(
        R.string.drive_fault_unknown,
        R.string.drive_fault_unknown_advice,
        "invalid_client",
        "deleted_client",
    ),
    WRONG_TYPE(
        R.string.drive_fault_type,
        R.string.drive_fault_type_advice,
        "redirect_uri_mismatch",
        "unauthorized_client",
        "invalid_request",
        // Google asks for a secret only from a client that has one: Desktop or Web.
        "client_secret is missing",
    ),
    TOO_LATE(R.string.drive_fault_late, R.string.drive_fault_late_advice, "drive.sign-in.expired"),
    EXPIRED(R.string.drive_fault_expired, R.string.drive_fault_expired_advice, "invalid_grant"),
    NOT_GRANTED(
        R.string.drive_fault_unticked,
        R.string.drive_fault_unticked_advice,
        // The core's own words: the box was left unticked on Google's page.
        "access to google drive was not granted",
        "insufficientpermissions",
        "access_token_scope_insufficient",
        "insufficient_scope",
    ),
    ;

    companion object {
        fun of(error: Throwable): DriveFault? {
            val detail = error.asFerry().detail()
            val said = "${detail.message.orEmpty()} ${detail.code}".lowercase()
            return entries.firstOrNull { fault -> fault.names.any { it in said } }
        }
    }
}

fun DriveFault.problem(error: Throwable) = Problem(headline, advice, error.asFerry().detail().code)
