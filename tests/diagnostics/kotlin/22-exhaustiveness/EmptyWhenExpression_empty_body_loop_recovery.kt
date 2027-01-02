//! verdict: kotlinc 2.5.0 reject h=f7ebe2e6bf7c60ea CONDITION_TYPE_MISMATCH@3:12 NO_ELSE_IN_WHEN@3:12 INITIALIZER_TYPE_MISMATCH@5:18
fun f(n: Int) {
    while (when (n) {});
        // ^^^^^^^^^^^ K22004 empty-body-loop-recovery
    val bad: Int = "text" //~ K08001
}
