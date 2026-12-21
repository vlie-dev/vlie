fun f() {
    while (true) { break@missing }
                     // ^^^^^^^^ K19004
}
