//! cst: both
package com.example

data class Person(val name: String, val age: Int)

fun greet(person: Person): String {
    return "Hello, ${person.name}!"
}
