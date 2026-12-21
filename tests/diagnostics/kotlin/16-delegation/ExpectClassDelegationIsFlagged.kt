interface Named {
    fun name(): String
}

expect class Holder : Named by delegate
                   // ^^^^^ K16005
