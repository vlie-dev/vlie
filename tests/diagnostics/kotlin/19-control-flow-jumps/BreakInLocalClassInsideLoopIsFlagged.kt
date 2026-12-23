fun f() {
    while (true) {
        class C { init { break } }
//                       ^^^^^ K19001
    }
}
