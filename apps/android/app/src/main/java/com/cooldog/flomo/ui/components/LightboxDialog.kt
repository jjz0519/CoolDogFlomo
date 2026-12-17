package com.cooldog.flomo.ui.components

import android.graphics.Bitmap
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.cooldog.flomo.data.CoolDogRepository
import com.cooldog.flomo.ui.theme.FlomoColors
import com.cooldog.flomo.ui.theme.safeTopHorizontalWindowInsets
import uniffi.core_uniffi.FfiAttachment
import kotlin.math.abs

@Composable
fun LightboxDialog(
    attachments: List<FfiAttachment>,
    initialIndex: Int,
    repository: CoolDogRepository,
    onDismiss: () -> Unit,
) {
    if (attachments.isEmpty()) return
    val pagerState = rememberPagerState(
        initialPage = initialIndex.coerceIn(0, attachments.lastIndex),
        pageCount = { attachments.size },
    )

    BackHandler(onBack = onDismiss)

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black),
    ) {
        HorizontalPager(
            state = pagerState,
            modifier = Modifier.fillMaxSize(),
        ) { page ->
            ZoomableAttachmentPage(
                attachment = attachments[page],
                repository = repository,
                isCurrentPage = pagerState.currentPage == page,
                onSingleTap = onDismiss,
            )
        }

        // Top overlay: counter + close
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .windowInsetsPadding(safeTopHorizontalWindowInsets())
                .padding(horizontal = 16.dp, vertical = 12.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "${pagerState.currentPage + 1} / ${attachments.size}",
                color = Color.White,
                fontSize = 14.sp,
            )
            IconButton(
                onClick = onDismiss,
                modifier = Modifier
                    .size(38.dp)
                    .background(Color.White.copy(alpha = 0.16f), CircleShape),
            ) {
                Icon(
                    imageVector = Icons.Outlined.Close,
                    contentDescription = "关闭",
                    tint = Color.White,
                )
            }
        }
    }
}

@Composable
private fun ZoomableAttachmentPage(
    attachment: FfiAttachment,
    repository: CoolDogRepository,
    isCurrentPage: Boolean,
    onSingleTap: () -> Unit,
) {
    var bitmap by remember(attachment.id) {
        mutableStateOf<Bitmap?>(
            repository.getCachedBitmap(attachment.id, thumb = false)
                ?: repository.getCachedBitmap(attachment.id, thumb = true)
        )
    }
    var loadingFull by remember(attachment.id) { mutableStateOf(true) }
    var scale by remember(attachment.id) { mutableFloatStateOf(1f) }
    var offset by remember(attachment.id) { mutableStateOf(Offset.Zero) }
    var containerSize by remember { mutableStateOf(IntSize.Zero) }

    // Reset zoom when swiping away to another page
    LaunchedEffect(isCurrentPage) {
        if (!isCurrentPage && scale != 1f) {
            scale = 1f
            offset = Offset.Zero
        }
    }

    LaunchedEffect(attachment.id) {
        loadingFull = true
        val full = repository.loadAttachmentBitmap(attachment.id, thumb = false)
        if (full != null) {
            bitmap = full
        }
        loadingFull = false
    }

    fun clampOffset(raw: Offset, curScale: Float): Offset {
        if (curScale <= 1.01f || containerSize.width <= 0 || containerSize.height <= 0) {
            return Offset.Zero
        }
        val maxX = containerSize.width * (curScale - 1f) / 2f
        val maxY = containerSize.height * (curScale - 1f) / 2f
        return Offset(
            x = raw.x.coerceIn(-maxX, maxX),
            y = raw.y.coerceIn(-maxY, maxY),
        )
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .onSizeChanged { containerSize = it }
            .pointerInput(attachment.id) {
                detectTapGestures(
                    onTap = { onSingleTap() },
                    onDoubleTap = {
                        if (scale > 1.1f) {
                            scale = 1f
                            offset = Offset.Zero
                        } else {
                            scale = 2.5f
                            offset = Offset.Zero
                        }
                    },
                )
            }
            .pointerInput(attachment.id) {
                // Only consume drags when pinching (2+ fingers) or zoomed in;
                // at 1x zoom, single-finger horizontal swipes pass through to HorizontalPager.
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    do {
                        val event = awaitPointerEvent()
                        val activePointers = event.changes.count { it.pressed }
                        val zoomChange = event.calculateZoom()
                        val panChange = event.calculatePan()

                        val shouldHandleTransform = activePointers >= 2 || scale > 1.01f || abs(zoomChange - 1f) > 0.01f
                        if (shouldHandleTransform) {
                            val nextScale = (scale * zoomChange).coerceIn(1f, 4f)
                            val maxX = if (containerSize.width > 0) containerSize.width * (nextScale - 1f) / 2f else 0f
                            val proposed = if (nextScale > 1.01f) {
                                Offset(offset.x + panChange.x, offset.y + panChange.y)
                            } else {
                                Offset.Zero
                            }
                            val atHorizontalEdge = activePointers == 1 &&
                                nextScale > 1.01f &&
                                ((offset.x >= maxX - 1f && panChange.x > 0f) ||
                                    (offset.x <= -maxX + 1f && panChange.x < 0f))

                            scale = nextScale
                            offset = clampOffset(proposed, nextScale)

                            if (!atHorizontalEdge) {
                                event.changes.forEach { change ->
                                    if (change.positionChanged()) {
                                        change.consume()
                                    }
                                }
                            }
                        }
                    } while (event.changes.any { it.pressed })
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        val bmp = bitmap
        if (bmp != null) {
            Image(
                bitmap = bmp.asImageBitmap(),
                contentDescription = "大图预览",
                contentScale = ContentScale.Fit,
                modifier = Modifier
                    .fillMaxSize()
                    .graphicsLayer(
                        scaleX = scale,
                        scaleY = scale,
                        translationX = offset.x,
                        translationY = offset.y,
                    ),
            )
        }
        if (loadingFull && bmp == null) {
            CircularProgressIndicator(
                color = FlomoColors.Accent,
                modifier = Modifier.size(32.dp),
            )
        }
    }
}
