object Singleton

enum class Color { RED }

annotation class Marker

class A : Singleton
       // ^^^^^^^^^ K13002

class B : Color
       // ^^^^^ K13002

class C : Marker
       // ^^^^^^ K13002
