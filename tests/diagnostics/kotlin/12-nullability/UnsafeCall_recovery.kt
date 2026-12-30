//! verdict: kotlinc 2.5.0 reject h=4282ccff37d1efdc UNSAFE_CALL@4:32 INITIALIZER_TYPE_MISMATCH@8:20 UNRESOLVED_REFERENCE@12:7 UNRESOLVED_REFERENCE@13:7 UNSAFE_CALL@14:6 UNSAFE_CALL@15:6 UNSAFE_CALL@21:11
//! tests: K12004 recovery
//! tests: K12004 unresolved-member
fun length(s: String?): Int = s.length
                           // ^ K12004

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}

fun missingMember(s: String?) {
    s.missing() //~ K06004
    s.missing //~ K06004
    s.length //~ K12004
    s.isEmpty() //~ K12004
}

class CallableHolder(val invokeMe: () -> Unit)

fun callMemberProperty(holder: CallableHolder?) {
    holder.invokeMe() //~ K12004
}
