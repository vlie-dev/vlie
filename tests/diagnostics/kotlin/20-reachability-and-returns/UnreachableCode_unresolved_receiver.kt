//! enable: K20003
//! verdict: kotlinc 2.5.0 reject h=f2e3b8eff1d0d008 UNRESOLVED_REFERENCE@7:10 UNRESOLVED_REFERENCE@8:15 CANNOT_INFER_PARAMETER_TYPE@8:20 CANNOT_INFER_PARAMETER_TYPE@8:20 UNRESOLVED_REFERENCE@13:13 CANNOT_INFER_PARAMETER_TYPE@13:20 UNRESOLVED_REFERENCE@17:10 CANNOT_INFER_PARAMETER_TYPE@18:13 UNRESOLVED_REFERENCE@18:29
//! at: K06001@7:10 K06004@13:13 K06001@17:10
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
