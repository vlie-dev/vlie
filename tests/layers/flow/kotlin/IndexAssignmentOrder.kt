fun f(a: IntArray, i: () -> Int, v: () -> Int) {
    a[i()] = v()
}
