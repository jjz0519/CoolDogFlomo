import uniffi.core_uniffi.CoolDogClient
import uniffi.core_uniffi.FfiListMemosQuery
import uniffi.core_uniffi.parseMemoSyntax
import java.nio.file.Files

fun main() {
    val tmpDir = Files.createTempDirectory("cooldog-uniffi-smoke").toFile()
    try {
        val parsed = parseMemoSyntax("Hello #工作/项目A and #AI")
        check(parsed.tags == listOf("工作", "工作/项目A", "AI")) {
            "Unexpected parsed tags: ${parsed.tags}"
        }

        val client = CoolDogClient.open(tmpDir.absolutePath)
        client.use { c ->
            // 1. Create
            val created = c.createMemo("Kotlin UniFFI 增删查冒烟测试 #移动/Android #测试", null, emptyList())
            println("Created memo id=${created.id} tags=${created.tags}")
            check(created.tags.contains("移动"))
            check(created.tags.contains("移动/Android"))

            // 2. Get
            val fetched = c.getMemo(created.id)
            check(fetched.content == created.content)

            // 3. List & Search (FTS5 + tag aggregation)
            val listed = c.listMemos(
                FfiListMemosQuery(
                    view = "all",
                    tags = listOf("移动"),
                    date = null,
                    dateFrom = null,
                    dateTo = null,
                    hasAttachments = null,
                    isStarred = null,
                    isPinned = null,
                    sort = "created_desc",
                    search = "冒烟测试",
                    limit = 20u,
                    offset = null,
                )
            )
            check(listed.size == 1 && listed[0].id == created.id)

            // 4. Update
            val updated = c.updateMemo(created.id, "Kotlin UniFFI 已更新内容 #移动/Android", emptyList(), emptyList())
            check(updated.content.contains("已更新内容"))

            // 5. Pin & Star
            val pinned = c.togglePin(created.id)
            check(pinned.isPinned)
            val starred = c.toggleStar(created.id)
            check(starred.isStarred)

            // 6. Stats & Tag tree
            val stats = c.getOverviewStats()
            check(stats.totalMemos == 1u)
            val tree = c.getTagTree()
            check(tree.isNotEmpty() && tree[0].fullPath == "移动")

            // 7. Soft delete -> List empty -> Restore -> Purge
            c.softDeleteMemo(created.id)
            val emptyQuery = FfiListMemosQuery(
                view = "all",
                tags = emptyList(),
                date = null,
                dateFrom = null,
                dateTo = null,
                hasAttachments = null,
                isStarred = null,
                isPinned = null,
                sort = "created_desc",
                search = null,
                limit = 20u,
                offset = null,
            )
            check(c.listMemos(emptyQuery).isEmpty())
            val restored = c.restoreMemo(created.id)
            check(restored.deletedAt == null)
            c.purgeMemo(created.id)
            check(c.listMemos(emptyQuery).isEmpty())
        }
        println("UNIFFI_KOTLIN_SMOKE_OK")
    } finally {
        tmpDir.deleteRecursively()
    }
}
