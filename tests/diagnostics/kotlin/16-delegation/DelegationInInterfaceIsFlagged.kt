interface Base {
    fun f()
}

interface Derived : Base by stub
                 // ^^^^ K16002
