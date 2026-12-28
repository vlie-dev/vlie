//! verdict: kotlinc 2.4.20 accept h=1322c69292ebf4b0
//! tests: K15001 explicit-receiver-opt-in
//! expect: none
@RequiresOptIn
annotation class Unstable

class Api {
    @Unstable fun unstableMethod() {}
}

@OptIn(Unstable::class)
fun allowed(api: Api) {
    api.unstableMethod()
}
