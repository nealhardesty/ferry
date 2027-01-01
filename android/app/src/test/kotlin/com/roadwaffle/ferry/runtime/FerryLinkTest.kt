package com.roadwaffle.ferry.runtime

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Links go to the same places as on an iPhone, and nowhere else. */
class FerryLinkTest {
    private fun leads(
        link: String,
        to: Destination?,
    ) = assertEquals(link, to, FerryLink.destination(link))

    @Test
    fun `a sync, its question and the list`() {
        leads("ferry://sync/7", Destination.Sync(7))
        leads("FERRY://Sync/7/", Destination.Sync(7))
        leads("ferry://sync/7/run", Destination.AskToRun(7))
        leads("ferry://syncs", Destination.Syncs)
        leads("ferry://sync/", Destination.Syncs)
        leads("ferry://sync/0", Destination.Syncs)
        leads("ferry://sync/all/run", Destination.Syncs)
    }

    @Test
    fun `a folder or a file, with every kind of name`() {
        leads("ferry://open?location=3", Destination.Folder(3, ""))
        leads("ferry://open?location=3&path=/Trip/", Destination.Folder(3, "Trip"))
        leads("ferry://open?path=a%20b%2Fc%26d.txt&location=3", Destination.Folder(3, "a b/c&d.txt"))
        leads("ferry://open/?location=3&path=1+1=2.txt", Destination.Folder(3, "1+1=2.txt"))
        leads("ferry://open?location=3&path=caf%C3%A9", Destination.Folder(3, "café"))
    }

    @Test
    fun `what climbs, is cut short or is not known leads nowhere`() {
        listOf(
            "ferry://open?location=3&path=../x",
            "ferry://open?location=3&path=a%2F..%2F..%2Fx",
            "ferry://open?location=3&path=a%2",
            "ferry://open?location=3&path=a%00b",
            "ferry://open?path=a",
            "ferry://open?location=-1",
            "ferry://sync/7/delete",
            "ferry://sync/7/run/now",
            "ferry://import#key",
            "ferry://google-client?id=x",
            "ferry://",
            "https://sync/7",
            "",
        ).forEach { leads(it, null) }
        assertNull(FerryLink.destination(null))
    }
}
