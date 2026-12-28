//! options: -Xlocal-type-aliases
//! verdict: kotlinc 2.4.20 reject h=25c2df5cf7eb1d14 UNRESOLVED_REFERENCE@7:23 UNRESOLVED_REFERENCE@9:25 UNRESOLVED_REFERENCE@11:32
// A typealias gives no access to the classes nested in what it names.
fun f() {
    typealias Count = Int
    typealias Entries = Map<String, Int>
    val absent: Count.Absent = 1
//                    ^^^^^^ K06001 alias-as-qualifier
    val nested: Entries.Entry<String, Int>? = null
//                      ^^^^^ K06001 alias-as-qualifier
    val inArgument: List<Count.Absent>? = null
//                             ^^^^^^ K06001 alias-as-qualifier
    val bare: List<Count> = listOf(1)
}
