//! tests: K06001 cyclic-type-aliases
//! verdict: kotlinc 2.4.20 reject h=bf5ad6e5c0334e8b RECURSIVE_TYPEALIAS_EXPANSION@3:20 RECURSIVE_TYPEALIAS_EXPANSION@4:24 RECURSIVE_TYPEALIAS_EXPANSION@5:19 RECURSIVE_TYPEALIAS_EXPANSION@6:20 RECURSIVE_TYPEALIAS_EXPANSION@8:21 RECURSIVE_TYPEALIAS_EXPANSION@9:27 UNRESOLVED_REFERENCE@11:41 CYCLIC_INHERITANCE_HIERARCHY@13:18 RECURSIVE_TYPEALIAS_EXPANSION@13:53
typealias Itself = Itself
typealias InArgument = List<InArgument>
typealias First = Second
typealias Second = First
class Members {
    typealias Own = Own //~ K06001
    typealias Qualified = Members.Qualified //~ K06001
}
typealias ThroughNested = ThroughNested.Nested //~ K06001
open class Foo
class Inherits : Inherits.Base() { typealias Base = Foo } //~ K06001
fun use(a: Itself, b: InArgument, c: First, d: ThroughNested) {}
