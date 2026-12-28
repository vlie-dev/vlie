//! verdict: kotlinc 2.4.20 reject h=7e3e2807a7ab3834 OPT_IN_USAGE_ERROR@15:9 OPT_IN_USAGE_ERROR@25:10
//! tests: K15001 default-error-level
//! tests: K15001 explicit-receiver-opt-in
//! tests: K15001 recovery
// kotlinc 2.4.20: OPT_IN_USAGE_ERROR on the unannotated call; the opted-in call is accepted.
@RequiresOptIn
annotation class Unstable

class Api {
    @Unstable
    fun unstableMethod() {}
}

fun caller(api: Api) {
    api.unstableMethod()
 // ^^^^^^^^^^^^^^^^^^^^ K15001 explicit-receiver-call
}

@OptIn(Unstable::class)
fun allowed(api: Api) {
    api.unstableMethod()
}

fun nullableCaller(api: Api?) {
    api?.unstableMethod()
 // ^^^^^^^^^^^^^^^^^^^^^ K15001 safe-receiver-call
}
