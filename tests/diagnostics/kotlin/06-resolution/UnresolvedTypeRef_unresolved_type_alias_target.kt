//! verdict: kotlinc 2.4.20 reject h=95b518b454944b3a UNRESOLVED_REFERENCE@3:22 UNRESOLVED_REFERENCE@8:24
//! tests: K06001 unresolved-type-alias-target
typealias Callback = OnComplete
                  // ^^^^^^^^^^ K06001

typealias Boxed<T> = List<T>

typealias Names = List<Missing>
                    // ^^^^^^^ K06001
