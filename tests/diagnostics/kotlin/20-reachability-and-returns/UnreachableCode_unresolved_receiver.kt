//! verdict: kotlinc 2.4.20 reject h=f2e3b8eff1d0d008 UNRESOLVED_REFERENCE@6:10 UNRESOLVED_REFERENCE@7:15 CANNOT_INFER_PARAMETER_TYPE@7:20 CANNOT_INFER_PARAMETER_TYPE@7:20 UNRESOLVED_REFERENCE@12:13 CANNOT_INFER_PARAMETER_TYPE@12:20 UNRESOLVED_REFERENCE@16:10 CANNOT_INFER_PARAMETER_TYPE@17:13 UNRESOLVED_REFERENCE@17:29
//! at: K06001@6:10 K06004@12:13 K06001@16:10
//! tests: K20003 unresolved-receiver
fun use(value: Any?) {}

fun a(t: Gone) {
    val y = t.name.ifBlank { return }
    use(y)
}

fun b() {
    val y = gone().ifEmpty { error("empty") }
    use(y)
}

fun c(t: Gone) {
    val y = runCatching { t.load() }.getOrElse { return }
    use(y)
}
