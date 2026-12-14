package com.cooldog.flomo.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.PushPin
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.CleaningServices
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.DriveFileRenameOutline
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.PushPin
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Tag
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.cooldog.flomo.ui.theme.FlomoColors
import uniffi.core_uniffi.FfiTagNode

private fun filterTagNodes(nodes: List<FfiTagNode>, query: String): List<FfiTagNode> {
    val q = query.trim().removePrefix("#").lowercase()
    if (q.isEmpty()) return nodes
    val out = mutableListOf<FfiTagNode>()
    for (node in nodes) {
        val selfMatches = node.fullPath.lowercase().contains(q) || node.name.lowercase().contains(q)
        val filteredChildren = filterTagNodes(node.children, q)
        if (selfMatches || filteredChildren.isNotEmpty()) {
            out.add(node.copy(children = if (selfMatches) node.children else filteredChildren))
        }
    }
    return out
}

@Composable
fun TagTreeSection(
    tagTree: List<FfiTagNode>,
    selectedTags: List<String>,
    onSelectTag: (String) -> Unit,
    onTogglePinTag: (String) -> Unit,
    onRenameTag: (String, String) -> Unit,
    onCleanEmptyTags: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var searchOpen by remember { mutableStateOf(false) }
    var searchQuery by remember { mutableStateOf("") }
    val expandedMap = remember { mutableStateMapOf<String, Boolean>() }
    var renamingPath by remember { mutableStateOf<String?>(null) }
    var renameInput by remember { mutableStateOf("") }

    val hasQuery = searchQuery.trim().removePrefix("#").isNotEmpty()
    val filteredTree = remember(tagTree, searchQuery) { filterTagNodes(tagTree, searchQuery) }

    Column(modifier = modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = "全部标签",
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
                color = FlomoColors.TextMuted,
            )
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Box(
                    modifier = Modifier
                        .size(26.dp)
                        .clip(RoundedCornerShape(6.dp))
                        .background(if (searchOpen || hasQuery) FlomoColors.AccentSoft else Color.Transparent)
                        .clickable {
                            if (searchOpen) {
                                searchOpen = false
                                searchQuery = ""
                            } else {
                                searchOpen = true
                            }
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        Icons.Outlined.Search,
                        contentDescription = "搜索标签",
                        tint = if (searchOpen || hasQuery) FlomoColors.AccentDeep else FlomoColors.TextMuted,
                        modifier = Modifier.size(15.dp),
                    )
                }
                Row(
                    modifier = Modifier
                        .clip(RoundedCornerShape(6.dp))
                        .clickable { onCleanEmptyTags() }
                        .padding(horizontal = 6.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(
                        Icons.Outlined.CleaningServices,
                        contentDescription = "清理空标签",
                        tint = FlomoColors.TextMuted,
                        modifier = Modifier.size(13.dp),
                    )
                    Spacer(Modifier.width(3.dp))
                    Text("清理空标签", fontSize = 11.sp, color = FlomoColors.TextMuted)
                }
            }
        }

        if (searchOpen) {
            OutlinedTextField(
                value = searchQuery,
                onValueChange = { searchQuery = it },
                placeholder = { Text("搜索标签...", fontSize = 13.sp, color = FlomoColors.TextMuted) },
                singleLine = true,
                trailingIcon = {
                    IconButton(
                        onClick = {
                            if (searchQuery.isNotEmpty()) searchQuery = "" else searchOpen = false
                        },
                        modifier = Modifier.size(24.dp),
                    ) {
                        Icon(
                            Icons.Outlined.Close,
                            contentDescription = "清空",
                            tint = FlomoColors.TextMuted,
                            modifier = Modifier.size(15.dp),
                        )
                    }
                },
                colors = OutlinedTextFieldDefaults.colors(
                    focusedBorderColor = FlomoColors.Accent,
                    unfocusedBorderColor = FlomoColors.BorderLight,
                    focusedContainerColor = FlomoColors.BgCard,
                    unfocusedContainerColor = FlomoColors.BgCard,
                ),
                shape = RoundedCornerShape(8.dp),
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(bottom = 6.dp),
            )
        }

        if (tagTree.isEmpty()) {
            Text(
                text = "输入 #标签 自动创建",
                fontSize = 12.5.sp,
                color = FlomoColors.TextMuted,
                modifier = Modifier.padding(horizontal = 8.dp, vertical = 12.dp),
            )
        } else if (filteredTree.isEmpty()) {
            Text(
                text = "未找到匹配的标签",
                fontSize = 12.5.sp,
                color = FlomoColors.TextMuted,
                modifier = Modifier.padding(horizontal = 8.dp, vertical = 12.dp),
            )
        } else {
            TagTreeNodeList(
                nodes = filteredTree,
                depth = 0,
                selectedTags = selectedTags,
                forceExpand = hasQuery,
                expandedMap = expandedMap,
                onSelectTag = onSelectTag,
                onTogglePinTag = onTogglePinTag,
                onStartRename = { path ->
                    renamingPath = path
                    renameInput = path
                },
            )
        }
    }

    val targetRename = renamingPath
    if (targetRename != null) {
        AlertDialog(
            onDismissRequest = { renamingPath = null },
            containerColor = FlomoColors.BgCard,
            title = { Text("重命名标签") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        text = "将 #$targetRename 及其关联卡片批量更新为：",
                        fontSize = 13.sp,
                        color = FlomoColors.TextSecondary,
                    )
                    OutlinedTextField(
                        value = renameInput,
                        onValueChange = { renameInput = it },
                        singleLine = true,
                        placeholder = { Text("如：工作/项目B") },
                        colors = OutlinedTextFieldDefaults.colors(
                            focusedBorderColor = FlomoColors.Accent,
                            unfocusedBorderColor = FlomoColors.BorderLight,
                        ),
                    )
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        val cleaned = renameInput.trim().removePrefix("#")
                        if (cleaned.isNotEmpty() && cleaned != targetRename) {
                            onRenameTag(targetRename, cleaned)
                        }
                        renamingPath = null
                    },
                ) {
                    Text("确认重命名", color = FlomoColors.AccentDeep, fontWeight = FontWeight.SemiBold)
                }
            },
            dismissButton = {
                TextButton(onClick = { renamingPath = null }) { Text("取消") }
            },
        )
    }
}

@Composable
private fun TagTreeNodeList(
    nodes: List<FfiTagNode>,
    depth: Int,
    selectedTags: List<String>,
    forceExpand: Boolean,
    expandedMap: MutableMap<String, Boolean>,
    onSelectTag: (String) -> Unit,
    onTogglePinTag: (String) -> Unit,
    onStartRename: (String) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(1.dp)) {
        nodes.forEach { node ->
            key(node.fullPath) {
            val isSelected = node.fullPath in selectedTags
            val hasChildren = node.children.isNotEmpty()
            val isExpanded = forceExpand || (expandedMap[node.fullPath] ?: (depth == 0))
            var menuOpen by remember { mutableStateOf(false) }

            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(8.dp))
                    .background(if (isSelected) FlomoColors.Accent else Color.Transparent)
                    .clickable { onSelectTag(node.fullPath) }
                    .padding(
                        start = (8 + depth * 14).dp,
                        end = 4.dp,
                        top = 6.dp,
                        bottom = 6.dp,
                    ),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (hasChildren) {
                    Box(
                        modifier = Modifier
                            .size(20.dp)
                            .clip(RoundedCornerShape(4.dp))
                            .clickable { expandedMap[node.fullPath] = !isExpanded },
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            imageVector = if (isExpanded) Icons.Outlined.ExpandMore else Icons.Outlined.ChevronRight,
                            contentDescription = null,
                            tint = if (isSelected) Color.White else FlomoColors.TextMuted,
                            modifier = Modifier.size(15.dp),
                        )
                    }
                } else {
                    Spacer(Modifier.width(20.dp))
                }

                Icon(
                    imageVector = Icons.Outlined.Tag,
                    contentDescription = null,
                    tint = if (isSelected) Color.White else FlomoColors.AccentDeep,
                    modifier = Modifier.size(14.dp),
                )
                Spacer(Modifier.width(5.dp))

                Text(
                    text = node.name,
                    fontSize = 13.5.sp,
                    fontWeight = if (isSelected || node.isPinned) FontWeight.SemiBold else FontWeight.Normal,
                    color = if (isSelected) Color.White else FlomoColors.TextPrimary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )

                if (node.isPinned) {
                    Icon(
                        imageVector = Icons.Filled.PushPin,
                        contentDescription = "已置顶",
                        tint = if (isSelected) Color.White else FlomoColors.AccentDeep,
                        modifier = Modifier.size(12.dp),
                    )
                    Spacer(Modifier.width(4.dp))
                }

                Text(
                    text = node.count.toString(),
                    fontSize = 11.5.sp,
                    color = if (isSelected) Color.White.copy(alpha = 0.9f) else FlomoColors.TextMuted,
                )

                Box {
                    IconButton(
                        onClick = { menuOpen = true },
                        modifier = Modifier.size(24.dp),
                    ) {
                        Icon(
                            Icons.Outlined.MoreVert,
                            contentDescription = "标签操作",
                            tint = if (isSelected) Color.White else FlomoColors.TextMuted,
                            modifier = Modifier.size(14.dp),
                        )
                    }
                    DropdownMenu(
                        expanded = menuOpen,
                        onDismissRequest = { menuOpen = false },
                        containerColor = FlomoColors.BgCard,
                    ) {
                        DropdownMenuItem(
                            text = { Text(if (node.isPinned) "取消置顶" else "置顶标签") },
                            leadingIcon = {
                                Icon(
                                    if (node.isPinned) Icons.Filled.PushPin else Icons.Outlined.PushPin,
                                    contentDescription = null,
                                    modifier = Modifier.size(16.dp),
                                )
                            },
                            onClick = {
                                menuOpen = false
                                onTogglePinTag(node.fullPath)
                            },
                        )
                        DropdownMenuItem(
                            text = { Text("重命名标签") },
                            leadingIcon = {
                                Icon(
                                    Icons.Outlined.DriveFileRenameOutline,
                                    contentDescription = null,
                                    modifier = Modifier.size(16.dp),
                                )
                            },
                            onClick = {
                                menuOpen = false
                                onStartRename(node.fullPath)
                            },
                        )
                    }
                }
            }

            if (hasChildren && isExpanded) {
                TagTreeNodeList(
                    nodes = node.children,
                    depth = depth + 1,
                    selectedTags = selectedTags,
                    forceExpand = forceExpand,
                    expandedMap = expandedMap,
                    onSelectTag = onSelectTag,
                    onTogglePinTag = onTogglePinTag,
                    onStartRename = onStartRename,
                )
            }
            }
        }
    }
}
