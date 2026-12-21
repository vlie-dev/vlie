fun <T> f(g: (Any?) -> Unit) {
    g(T)
   // ^ K09016
}
