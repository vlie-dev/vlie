fun make() {
    val a = Animal("Rex")
         // ^^^^^^^^^^^^^ K14031 call-with-arguments
}

abstract class Animal(val name: String)
