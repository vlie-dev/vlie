class C {
    fun size() = size()
            // ^^^^^^^^ K10001 member-self-recursion
}
