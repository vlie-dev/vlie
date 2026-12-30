fun f(v: Any) = when {
    is String if v.length > 0 -> 1
 // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ K22007 guard-without-subject
    else -> 0
}
