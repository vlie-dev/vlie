//! tests: K14027 lambda-argument
//! expect: none
enum class E(val f: () -> Int) {
    X({ 1 }),
    Y(f = { 2 })
}
