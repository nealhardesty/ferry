package com.roadwaffle.ferry.ui.common

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.snapshotFlow

/**
 * A list that is at its top stays there when a line comes above what it shows. Compose holds on to the first item it
 * can see, so a line that is read later than the files, such as a repository's, would be there but out of sight.
 */
@Composable
fun StaysAtTop(list: LazyListState) =
    LaunchedEffect(list) {
        var atTop = list.firstVisibleItemIndex == 0 && list.firstVisibleItemScrollOffset == 0
        var moved = false
        snapshotFlow { list.isScrollInProgress to list.canScrollBackward }.collect { (moves, hasAbove) ->
            when {
                moves -> {
                    moved = true
                }

                moved -> {
                    moved = false
                    atTop = !hasAbove
                }

                atTop && hasAbove -> {
                    list.requestScrollToItem(0)
                }

                // What was above has gone.
                !hasAbove -> {
                    atTop = true
                }
            }
        }
    }
