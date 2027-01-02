package com.roadwaffle.ferry.ui.wide

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.transformLatest

/** What there is for the strip to say, as far as it decides when it comes and goes. */
internal enum class Said { NOTHING, RUNNING, NEWS }

/**
 * When the strip is there. It takes room from the list above it, so it must not come and go with every short run:
 * a run that is over at once is said only by how it ended, and between a run and its ending, or one run and the
 * next, the strip stays.
 */
@OptIn(ExperimentalCoroutinesApi::class)
internal fun Flow<Said>.steadied(): Flow<Boolean> =
    flow {
        var there = false
        distinctUntilChanged()
            .transformLatest { said ->
                when (said) {
                    Said.NOTHING -> {
                        if (there) delay(LINGER_MS)
                        emit(false)
                    }

                    Said.RUNNING -> {
                        if (!there) delay(SHORT_MS)
                        emit(true)
                    }

                    Said.NEWS -> {
                        emit(true)
                    }
                }
            }.collect {
                there = it
                emit(it)
            }
    }.distinctUntilChanged()

internal const val SHORT_MS = 600L
internal const val LINGER_MS = 500L
