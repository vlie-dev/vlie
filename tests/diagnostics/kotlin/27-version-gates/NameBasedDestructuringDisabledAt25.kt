//! language-version: 2.5
//! options: -XXLanguage:-NameBasedDestructuring
//! verdict: kotlinc 2.4.20 reject h=9200ebf79d5b95d3 UNSUPPORTED_FEATURE@8:9 UNSUPPORTED_FEATURE@9:9 UNSUPPORTED_FEATURE@11:9
data class Point(val x: Int, val y: Int)

fun f(p: Point): Int {
    (
        val a = x, //~ K27018 disabled-at-25-full-val
        var b = y, //~ K27018 disabled-at-25-full-var
    ) = p
    val [c, d] = p //~ K27018 disabled-at-25-bracket
    return a + b + c + d
}
