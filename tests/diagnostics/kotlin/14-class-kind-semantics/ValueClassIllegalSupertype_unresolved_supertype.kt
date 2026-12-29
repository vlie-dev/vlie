//! tests: K14026 unresolved-supertype
@JvmInline
value class V(val x: Int) : com.unknown.Base()
                                     // ^^^^ K06001
