//! verdict: kotlinc 2.4.20 reject h=d29f06fc0c70d8fb UNRESOLVED_REFERENCE@3:17 UNRESOLVED_REFERENCE@3:38
//! tests: K06001 unresolved-supertype
class Handler : AbstractProcessor(), Loggable {
             // ^^^^^^^^^^^^^^^^^ K06001
                                  // ^^^^^^^^ K06001
    val id: Int = 0
}
