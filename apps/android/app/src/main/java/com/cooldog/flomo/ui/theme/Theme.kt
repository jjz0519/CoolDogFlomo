package com.cooldog.flomo.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

enum class ThemeMode(val key: String, val label: String) {
    SYSTEM("system", "跟随系统"),
    LIGHT("light", "浅色"),
    DARK("dark", "深色");

    companion object {
        fun fromKey(raw: String?): ThemeMode =
            entries.firstOrNull { it.key.equals(raw?.trim(), ignoreCase = true) } ?: SYSTEM
    }
}

@Immutable
data class FlomoColorPalette(
    val isDark: Boolean,
    val bgCanvas: Color,
    val bgCard: Color,
    val bgSubtle: Color,
    val bgHover: Color,
    val bgActive: Color,
    val bgQuote: Color,
    val borderLight: Color,
    val borderCard: Color,
    val borderTable: Color,
    val textPrimary: Color,
    val textSecondary: Color,
    val textMuted: Color,
    val iconProminent: Color,
    val accent: Color,
    val accentStrong: Color,
    val accentDeep: Color,
    val accentSoft: Color,
    val accentSoftBorder: Color,
    val danger: Color,
    val dangerSoft: Color,
    val warning: Color,
    val warningBg: Color,
    val warningText: Color,
    val highlightBg: Color,
    val searchHitBg: Color,
    val searchHitText: Color,
    val refBg: Color,
    val refBorder: Color,
    val refText: Color,
    val codeBg: Color,
    val codeText: Color,
    val preBg: Color,
    val syncBusyBg: Color,
    val syncBusyText: Color,
    val syncErrBg: Color,
    val syncErrText: Color,
    val semanticBadgeBg: Color,
    val semanticBadgeText: Color,
    val neutralBadgeBg: Color,
    val neutralBadgeText: Color,
    val bannerGradientStart: Color,
    val bannerGradientEnd: Color,
    val snackbarBg: Color,
    val snackbarText: Color,
    val snackbarBorder: Color,
    // Heatmap 4-level Flomo emerald scale
    val heat0Bg: Color,
    val heat0Text: Color,
    val heat1Bg: Color,
    val heat1Text: Color,
    val heat2Bg: Color,
    val heat2Text: Color,
    val heat3Bg: Color,
    val heat3Text: Color,
)

val LightFlomoPalette = FlomoColorPalette(
    isDark = false,
    bgCanvas = Color(0xFFF5F6F7),
    bgCard = Color(0xFFFFFFFF),
    bgSubtle = Color(0xFFEFF1F3),
    bgHover = Color(0xFFEAECEF),
    bgActive = Color(0xFFE6F7EE),
    bgQuote = Color(0xFFF9FAFB),
    borderLight = Color(0xFFE7EAED),
    borderCard = Color(0xFFECEEF0),
    borderTable = Color(0xFFE2E6EA),
    textPrimary = Color(0xFF1F2329),
    textSecondary = Color(0xFF5C6370),
    textMuted = Color(0xFF8F959E),
    iconProminent = Color(0xFF2C323B),
    accent = Color(0xFF30CF79),
    accentStrong = Color(0xFF22B365),
    accentDeep = Color(0xFF168649),
    accentSoft = Color(0xFFE9F9F0),
    accentSoftBorder = Color(0xFFCDEED9),
    danger = Color(0xFFE5484D),
    dangerSoft = Color(0xFFFFECEC),
    warning = Color(0xFFF5A524),
    warningBg = Color(0xFFFEF3C7),
    warningText = Color(0xFF92400E),
    highlightBg = Color(0xFFFFF3A8),
    searchHitBg = Color(0xFFFDE68A),
    searchHitText = Color(0xFF78350F),
    refBg = Color(0xFFEFF6FF),
    refBorder = Color(0xFFDBEAFE),
    refText = Color(0xFF1D4ED8),
    codeBg = Color(0xFFF1F3F5),
    codeText = Color(0xFFC7254E),
    preBg = Color(0xFFF6F8FA),
    syncBusyBg = Color(0xFFE8F1FF),
    syncBusyText = Color(0xFF1D5FD1),
    syncErrBg = Color(0xFFFEE2E2),
    syncErrText = Color(0xFFB91C1C),
    semanticBadgeBg = Color(0xFFEEF2FF),
    semanticBadgeText = Color(0xFF4338CA),
    neutralBadgeBg = Color(0xFFF1F5F9),
    neutralBadgeText = Color(0xFF475569),
    bannerGradientStart = Color(0xFFFFFFFF),
    bannerGradientEnd = Color(0xFFF0FDF5),
    snackbarBg = Color(0xFFFFFFFF),
    snackbarText = Color(0xFF1F2329),
    snackbarBorder = Color(0xFFE2E6EA),
    heat0Bg = Color(0xFFEBEDF0),
    heat0Text = Color(0xFF9BA1A8),
    heat1Bg = Color(0xFFB7F2D0),
    heat1Text = Color(0xFF166534),
    heat2Bg = Color(0xFF48D688),
    heat2Text = Color(0xFF0B4A26),
    heat3Bg = Color(0xFF179C54),
    heat3Text = Color(0xFFFFFFFF),
)

val DarkFlomoPalette = FlomoColorPalette(
    isDark = true,
    bgCanvas = Color(0xFF121417),
    bgCard = Color(0xFF1B1F24),
    bgSubtle = Color(0xFF232830),
    bgHover = Color(0xFF2B313B),
    bgActive = Color(0xFF163326),
    bgQuote = Color(0xFF1F242B),
    borderLight = Color(0xFF2C323C),
    borderCard = Color(0xFF262C35),
    borderTable = Color(0xFF333A45),
    textPrimary = Color(0xFFECEFF4),
    textSecondary = Color(0xFFA7B0BC),
    textMuted = Color(0xFF7B8494),
    iconProminent = Color(0xFFDCE2EA),
    accent = Color(0xFF30CF79),
    accentStrong = Color(0xFF3DD684),
    accentDeep = Color(0xFF4ADE80),
    accentSoft = Color(0xFF173124),
    accentSoftBorder = Color(0xFF23523B),
    danger = Color(0xFFF87171),
    dangerSoft = Color(0xFF381C1E),
    warning = Color(0xFFFBBF24),
    warningBg = Color(0xFF3A2D12),
    warningText = Color(0xFFFCD34D),
    highlightBg = Color(0xFF534210),
    searchHitBg = Color(0xFF6B4F0E),
    searchHitText = Color(0xFFFEF08A),
    refBg = Color(0xFF1A2842),
    refBorder = Color(0xFF263B63),
    refText = Color(0xFF7CB2FF),
    codeBg = Color(0xFF272C36),
    codeText = Color(0xFFF472B6),
    preBg = Color(0xFF16191E),
    syncBusyBg = Color(0xFF1A2A47),
    syncBusyText = Color(0xFF7CB2FF),
    syncErrBg = Color(0xFF3B1D20),
    syncErrText = Color(0xFFFCA5A5),
    semanticBadgeBg = Color(0xFF232245),
    semanticBadgeText = Color(0xFFA5B4FC),
    neutralBadgeBg = Color(0xFF252B34),
    neutralBadgeText = Color(0xFF9CA6B5),
    bannerGradientStart = Color(0xFF1B1F24),
    bannerGradientEnd = Color(0xFF162B20),
    snackbarBg = Color(0xFF262B34),
    snackbarText = Color(0xFFF0F2F5),
    snackbarBorder = Color(0xFF3A424F),
    heat0Bg = Color(0xFF232830),
    heat0Text = Color(0xFF6E7684),
    heat1Bg = Color(0xFF19422C),
    heat1Text = Color(0xFF86EFAC),
    heat2Bg = Color(0xFF1E6E44),
    heat2Text = Color(0xFFD1FAE5),
    heat3Bg = Color(0xFF28A763),
    heat3Text = Color(0xFFFFFFFF),
)

val LocalFlomoColors = staticCompositionLocalOf { LightFlomoPalette }

object FlomoColors {
    val IsDark: Boolean @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.isDark
    val BgCanvas: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.bgCanvas
    val BgCard: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.bgCard
    val BgSubtle: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.bgSubtle
    val BgHover: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.bgHover
    val BgActive: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.bgActive
    val BgQuote: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.bgQuote
    val BorderLight: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.borderLight
    val BorderCard: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.borderCard
    val BorderTable: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.borderTable

    val TextPrimary: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.textPrimary
    val TextSecondary: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.textSecondary
    val TextMuted: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.textMuted
    val IconProminent: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.iconProminent

    val Accent: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.accent
    val AccentStrong: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.accentStrong
    val AccentDeep: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.accentDeep
    val AccentSoft: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.accentSoft
    val AccentSoftBorder: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.accentSoftBorder

    val Danger: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.danger
    val DangerSoft: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.dangerSoft
    val Warning: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.warning
    val WarningBg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.warningBg
    val WarningText: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.warningText

    val HighlightBg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.highlightBg
    val SearchHitBg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.searchHitBg
    val SearchHitText: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.searchHitText

    val RefBg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.refBg
    val RefBorder: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.refBorder
    val RefText: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.refText

    val CodeBg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.codeBg
    val CodeText: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.codeText
    val PreBg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.preBg

    val SyncBusyBg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.syncBusyBg
    val SyncBusyText: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.syncBusyText
    val SyncErrBg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.syncErrBg
    val SyncErrText: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.syncErrText

    val SemanticBadgeBg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.semanticBadgeBg
    val SemanticBadgeText: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.semanticBadgeText
    val NeutralBadgeBg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.neutralBadgeBg
    val NeutralBadgeText: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.neutralBadgeText

    val BannerGradientStart: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.bannerGradientStart
    val BannerGradientEnd: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.bannerGradientEnd

    val SnackbarBg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.snackbarBg
    val SnackbarText: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.snackbarText
    val SnackbarBorder: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.snackbarBorder

    val Heat0Bg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.heat0Bg
    val Heat0Text: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.heat0Text
    val Heat1Bg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.heat1Bg
    val Heat1Text: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.heat1Text
    val Heat2Bg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.heat2Bg
    val Heat2Text: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.heat2Text
    val Heat3Bg: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.heat3Bg
    val Heat3Text: Color @Composable @ReadOnlyComposable get() = LocalFlomoColors.current.heat3Text
}

private val FlomoLightColorScheme = lightColorScheme(
    primary = LightFlomoPalette.accent,
    onPrimary = Color.White,
    primaryContainer = LightFlomoPalette.accentSoft,
    onPrimaryContainer = LightFlomoPalette.accentDeep,
    secondary = LightFlomoPalette.accentDeep,
    onSecondary = Color.White,
    secondaryContainer = LightFlomoPalette.bgSubtle,
    onSecondaryContainer = LightFlomoPalette.textPrimary,
    background = LightFlomoPalette.bgCanvas,
    onBackground = LightFlomoPalette.textPrimary,
    surface = LightFlomoPalette.bgCard,
    onSurface = LightFlomoPalette.textPrimary,
    surfaceVariant = LightFlomoPalette.bgSubtle,
    onSurfaceVariant = LightFlomoPalette.textSecondary,
    surfaceContainerLow = LightFlomoPalette.bgCanvas,
    surfaceContainer = LightFlomoPalette.bgCard,
    surfaceContainerHigh = LightFlomoPalette.bgCard,
    surfaceContainerHighest = LightFlomoPalette.bgSubtle,
    inverseSurface = LightFlomoPalette.snackbarBg,
    inverseOnSurface = LightFlomoPalette.snackbarText,
    outline = LightFlomoPalette.borderLight,
    outlineVariant = LightFlomoPalette.borderCard,
    error = LightFlomoPalette.danger,
    onError = Color.White,
    errorContainer = LightFlomoPalette.dangerSoft,
    onErrorContainer = LightFlomoPalette.danger,
)

private val FlomoDarkColorScheme = darkColorScheme(
    primary = DarkFlomoPalette.accent,
    onPrimary = Color.White,
    primaryContainer = DarkFlomoPalette.accentSoft,
    onPrimaryContainer = DarkFlomoPalette.accentDeep,
    secondary = DarkFlomoPalette.accentDeep,
    onSecondary = Color(0xFF0A1F13),
    secondaryContainer = DarkFlomoPalette.bgSubtle,
    onSecondaryContainer = DarkFlomoPalette.textPrimary,
    background = DarkFlomoPalette.bgCanvas,
    onBackground = DarkFlomoPalette.textPrimary,
    surface = DarkFlomoPalette.bgCard,
    onSurface = DarkFlomoPalette.textPrimary,
    surfaceVariant = DarkFlomoPalette.bgSubtle,
    onSurfaceVariant = DarkFlomoPalette.textSecondary,
    surfaceContainerLow = DarkFlomoPalette.bgCanvas,
    surfaceContainer = DarkFlomoPalette.bgCard,
    surfaceContainerHigh = DarkFlomoPalette.bgCard,
    surfaceContainerHighest = DarkFlomoPalette.bgHover,
    inverseSurface = DarkFlomoPalette.snackbarBg,
    inverseOnSurface = DarkFlomoPalette.snackbarText,
    outline = DarkFlomoPalette.borderLight,
    outlineVariant = DarkFlomoPalette.borderCard,
    error = DarkFlomoPalette.danger,
    onError = Color.White,
    errorContainer = DarkFlomoPalette.dangerSoft,
    onErrorContainer = DarkFlomoPalette.danger,
)

// Do NOT hardcode colors in Typography so LocalContentColor works across Light/Dark themes and Snackbars.
private val FlomoTypography = Typography(
    titleLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Bold,
        fontSize = 18.sp,
        lineHeight = 24.sp,
    ),
    titleMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 15.5.sp,
        lineHeight = 22.sp,
    ),
    titleSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 13.5.sp,
        lineHeight = 19.sp,
    ),
    bodyLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 15.sp,
        lineHeight = 24.sp,
    ),
    bodyMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 14.sp,
        lineHeight = 22.sp,
    ),
    bodySmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 12.sp,
        lineHeight = 17.sp,
    ),
    labelMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Medium,
        fontSize = 12.sp,
        lineHeight = 16.sp,
    ),
    labelSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Medium,
        fontSize = 11.sp,
        lineHeight = 14.sp,
    ),
)

@Composable
fun isDarkThemeFor(mode: ThemeMode): Boolean = when (mode) {
    ThemeMode.SYSTEM -> isSystemInDarkTheme()
    ThemeMode.LIGHT -> false
    ThemeMode.DARK -> true
}

@Composable
fun CoolDogFlomoTheme(
    darkTheme: Boolean = false,
    content: @Composable () -> Unit,
) {
    val palette = if (darkTheme) DarkFlomoPalette else LightFlomoPalette
    val colorScheme = if (darkTheme) FlomoDarkColorScheme else FlomoLightColorScheme
    CompositionLocalProvider(LocalFlomoColors provides palette) {
        MaterialTheme(
            colorScheme = colorScheme,
            typography = FlomoTypography,
            content = content,
        )
    }
}
