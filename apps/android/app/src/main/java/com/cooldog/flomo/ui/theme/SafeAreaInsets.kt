package com.cooldog.flomo.ui.theme

import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.mandatorySystemGestures
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.waterfall
import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.dp

/**
 * Device-adaptive safe area insets that account for each phone model's status bar,
 * camera punch-hole / notch (displayCutout), curved waterfall edges, 3-button / gesture
 * navigation bar, and mandatory bottom gesture area (even when the gesture indicator pill
 * is hidden in OEM settings).
 */
@Composable
fun safeTopWindowInsets(): WindowInsets =
    WindowInsets.systemBars
        .union(WindowInsets.displayCutout)
        .union(WindowInsets.waterfall)
        .only(WindowInsetsSides.Top)

@Composable
fun safeHorizontalWindowInsets(): WindowInsets =
    WindowInsets.systemBars
        .union(WindowInsets.displayCutout)
        .union(WindowInsets.waterfall)
        .only(WindowInsetsSides.Horizontal)

@Composable
fun safeBottomWindowInsets(): WindowInsets =
    WindowInsets.navigationBars
        .union(WindowInsets.displayCutout)
        .union(WindowInsets.waterfall)
        .union(WindowInsets.mandatorySystemGestures)
        .only(WindowInsetsSides.Bottom)
        .union(WindowInsets(bottom = 8.dp))

@Composable
fun safeTopHorizontalWindowInsets(): WindowInsets =
    safeTopWindowInsets().union(safeHorizontalWindowInsets())

@Composable
fun safeSystemWindowInsets(): WindowInsets =
    safeTopHorizontalWindowInsets().union(safeBottomWindowInsets())

@Composable
fun safeDrawerWindowInsets(): WindowInsets =
    safeSystemWindowInsets().only(WindowInsetsSides.Vertical + WindowInsetsSides.Start)

@Composable
fun safeBottomWithImeWindowInsets(): WindowInsets =
    WindowInsets.ime.union(safeBottomWindowInsets())
