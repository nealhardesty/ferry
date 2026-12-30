package com.roadwaffle.ferry.ui.wide

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.ferry_ffi.FavouritePlace

class PlaceTest {
    private fun favorite(
        id: Long,
        path: String,
        isFolder: Boolean = true,
    ) = FavouritePlace(id = id, locationId = 3, path = path, isFolder = isFolder, name = path)

    @Test
    fun `a place is the same after a launch`() {
        listOf(Place.Folder(3, "a|b/c"), Place.Folder(3, ""), Place.Recents, Place.Syncs, Place.Sync(9)).forEach {
            assertEquals(it, Place.of(it.text))
        }
        listOf(null, "", "sync|x", "folder", "later").forEach { assertNull(Place.of(it)) }
    }

    @Test
    fun `what a screen is part of is kept with it`() {
        val facts = mapOf("a" to Fact(Place.Folder(1, "x"), root = true), "b" to Fact(Place.Elsewhere, root = false))
        assertEquals(facts, Shell.factsOf(Shell.textsOf(facts)))
    }

    @Test
    fun `one row is marked, a favorite before its location`() {
        val favorites = listOf(favorite(1, "Photos"), favorite(2, "a.txt", isFolder = false))
        assertEquals(Marked(favoriteId = 1), Marked.of(Place.Folder(3, "Photos"), favorites))
        assertEquals(Marked(locationId = 3), Marked.of(Place.Folder(3, "a.txt"), favorites))
        assertEquals(Marked(locationId = 3), Marked.of(Place.Folder(3, ""), favorites))
        assertEquals(Marked(locationId = 4), Marked.of(Place.Folder(4, "Photos"), favorites))
        assertEquals(Marked(syncId = 5), Marked.of(Place.Sync(5), favorites))
        assertEquals(Marked(), Marked.of(null, favorites))
    }

    @Test
    fun `back climbs one folder at a time`() {
        assertEquals(listOf(""), crumbs(""))
        assertEquals(listOf("", "a", "a/b"), crumbs("a/b"))
    }
}
