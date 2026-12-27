//! verdict: kotlinc 2.4.20 reject h=f2e3b8eff1d0d008 UNRESOLVED_REFERENCE@5:10 UNRESOLVED_REFERENCE@6:15 CANNOT_INFER_PARAMETER_TYPE@6:20 CANNOT_INFER_PARAMETER_TYPE@6:20 UNRESOLVED_REFERENCE@11:13 CANNOT_INFER_PARAMETER_TYPE@11:20 UNRESOLVED_REFERENCE@15:10 CANNOT_INFER_PARAMETER_TYPE@16:13 UNRESOLVED_REFERENCE@16:29
//! at: K06001@5:10 K06004@11:13 K06001@15:10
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
