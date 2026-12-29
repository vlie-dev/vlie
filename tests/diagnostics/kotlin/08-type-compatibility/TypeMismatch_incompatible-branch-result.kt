//! tests: K08001 elvis-results-fit
//! tests: K08001 if-results-fit
//! tests: K08001 when-results-fit
//! tests: K08001 try-results-fit
//! tests: K08001 incompatible-branch-result
//! verdict: kotlinc 2.4.20 reject h=b82c0023afab9269 INITIALIZER_TYPE_MISMATCH@21:24 INITIALIZER_TYPE_MISMATCH@22:25
// Each result of a branching expression meets the declared type, whatever
// supertype the results share.
interface A
interface B
interface C : A, B
interface D : A, B

fun branches(b: Boolean, c: C?, d: D?, x: Any?) {
    val asA: A? = c ?: d
    val asB: B? = if (b) c else d
    val entry: B? = when { b -> c; else -> d }
    val text: String = when (x) { is String -> x; else -> return }
    val tried: B? = try { c } catch (e: Exception) { d }

    val wrong: String? = if (b) c else d //~ K08001
    val wrongEntry: Int = when (x) { is String -> x; else -> return } //~ K08001
}
