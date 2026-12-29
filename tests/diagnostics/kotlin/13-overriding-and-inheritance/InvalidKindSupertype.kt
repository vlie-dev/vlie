//! verdict: kotlinc 2.4.20 reject h=93e7a434e0a5f329 SINGLETON_IN_SUPERTYPE@8:11 FINAL_SUPERTYPE@11:11 EXTENDING_AN_ANNOTATION_CLASS_ERROR@14:11 FINAL_SUPERTYPE@14:11 SUPERTYPE_NOT_A_CLASS_OR_INTERFACE@17:14
object Singleton

enum class Color { RED }

annotation class Marker

class A : Singleton
       // ^^^^^^^^^ K13014

class B : Color
       // ^^^^^ K13016

class C : Marker
       // ^^^^^^ K13016

class D<T> : T
          // ^ K13015
