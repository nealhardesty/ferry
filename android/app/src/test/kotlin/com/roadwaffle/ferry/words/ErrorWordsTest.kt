package com.roadwaffle.ferry.words

import com.roadwaffle.ferry.R
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.ferry_ffi.ErrorDetail
import uniffi.ferry_ffi.ErrorKind

class ErrorWordsTest {
    @Test
    fun `a name that a card cannot hold is said to be the trouble, not the place`() {
        for (reason in listOf("forbidden_character", "trailing_dot", "reserved", "too_long")) {
            val code = "store.unsupported.name_$reason"
            val said = problemFor(ErrorDetail(code, false, null, null), ErrorKind.UNSUPPORTED)
            assertEquals(code, R.string.error_name, said.headline)
        }
    }
}
