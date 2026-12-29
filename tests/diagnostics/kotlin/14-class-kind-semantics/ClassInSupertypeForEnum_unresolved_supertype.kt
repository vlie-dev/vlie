//! tests: K14018 unresolved-supertype
enum class E : com.unknown.Foo() {
                        // ^^^ K06001
    A
}
