//! tests: K14007 uncertain-signature
//! verdict: kotlinc 2.4.20 reject h=64bc8da3c6ec2837 UNRESOLVED_REFERENCE@4:20 UNRESOLVED_REFERENCE@9:20 FUN_INTERFACE_WRONG_COUNT_OF_ABSTRACT_MEMBERS@13:1
interface Left {
    fun run(value: Missing)
//                 ^^^^^^^ K06001
}

interface Right {
    fun run(value: Absent)
//                 ^^^^^^ K06001
}

fun interface Either : Left, Right
