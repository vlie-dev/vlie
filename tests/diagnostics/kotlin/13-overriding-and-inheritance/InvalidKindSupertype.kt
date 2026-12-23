object Singleton

enum class Color { RED }

annotation class Marker

class A : Singleton
       // ^^^^^^^^^ K13014

class B : Color
       // ^^^^^ K13015

class C : Marker
       // ^^^^^^ K13015
