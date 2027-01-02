fun outer() {
    class T
    class Local<T>(val value: T)
    val outside: T? = null
}
