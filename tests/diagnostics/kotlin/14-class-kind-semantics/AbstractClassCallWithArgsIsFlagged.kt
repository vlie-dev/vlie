fun make() {
    val a = Animal("Rex")
         // ^^^^^^^^^^^^^ K14031
}

abstract class Animal(val name: String)
