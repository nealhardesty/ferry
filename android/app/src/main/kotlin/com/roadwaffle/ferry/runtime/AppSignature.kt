package com.roadwaffle.ferry.runtime

import android.content.Context
import android.content.pm.PackageManager
import java.security.MessageDigest

/** Who signed the copy of Ferry that is running: what Google asks for when a client is made for it. */
data class AppSignature(
    val packageName: String,
    /** The certificate's SHA-1, as Google's page takes it: "AB:CD:…". */
    val sha1: String,
    /** Whether this is a release from GitHub, or a copy somebody signed with a key of their own. */
    val isRelease: Boolean,
) {
    companion object {
        const val RELEASE_PACKAGE = "com.roadwaffle.ferry"

        /** The release certificate, as README publishes it. */
        const val RELEASE_SHA256 = "2d689eaf7160350af9f066818f7e9df5e88b93fb7c80b2a70e68c1b8712f225a"

        /** Read from the installed app itself, never from what a build believes of itself. */
        fun of(context: Context): AppSignature? {
            val info =
                context.packageManager
                    .getPackageInfo(context.packageName, PackageManager.GET_SIGNING_CERTIFICATES)
                    .signingInfo
            val certificate = info?.apkContentsSigners?.firstOrNull()?.toByteArray() ?: return null
            return of(context.packageName, certificate)
        }

        fun of(
            packageName: String,
            certificate: ByteArray,
        ) = AppSignature(
            packageName,
            sha1 = digest("SHA-1", certificate).joinToString(":") { "%02X".format(it) },
            isRelease =
                packageName == RELEASE_PACKAGE &&
                    digest("SHA-256", certificate).joinToString("") { "%02x".format(it) } == RELEASE_SHA256,
        )

        private fun digest(
            name: String,
            of: ByteArray,
        ) = MessageDigest.getInstance(name).digest(of)
    }
}
