//! enable: K20003
//! verdict: kotlinc 2.5.0 accept h=e37baeb4c4f092cd RETURN_VALUE_NOT_USED@40:22 RETURN_VALUE_NOT_USED@45:15 RETURN_VALUE_NOT_USED@55:17 RETURN_VALUE_NOT_USED@60:15
class W(val next: W?)

fun returnOperand(x: W?): W? {
    if (x != null || return null) return x.next
    return null //~ K20003 unreachable-after-condition
}

fun throwOperand(x: W?): W? {
    if (x != null || throw Exception()) return x.next
    return null //~ K20003 unreachable-after-condition
}

fun falseConjunction(x: W?): W? {
    if (x == null && return null) return null //~ K20003 unreachable-branch
    return x.next
}

fun afterExpression(x: W?): W? {
    x != null || return null
    return x.next
}

fun emptyBranch(x: W?): W? {
    if (x == null && return null) { } //~ K20003 unreachable-branch
    return x.next
}

fun deadLiteralPath(x: W?, flag: Boolean): W? {
    if (flag) { false || return null } else { x!! }
    return x.next
}
fun deadConjunctionPath(x: W?, flag: Boolean): W? {
    if (flag) { true && throw Exception() } else { x!! }
    return x.next
}

fun nestedDeadPath(x: W?, flag: Boolean): W? {
    if (flag) { true && (false || return null) } else { x!! }
    return x.next
}

fun nestedAfterExpression(x: W?): W? {
    x != null || (false || return null)
    return x.next
}

fun nestedCondition(x: W?): W? {
    if (x != null || (false || return null)) return x.next
    return null //~ K20003 unreachable-after-condition
}

fun negatedDeadPath(x: W?, flag: Boolean): W? {
    if (flag) { !(false || return null) } else { x!! }
    return x.next
}

fun negatedDeadOperand(x: W?): W? {
    x != null || !(false || return null)
    return x.next
}
