package com.example

class KotlinDog(name: String) : KotlinAnimal(name), KotlinSwimmer {
    override fun sound(): String = "woof"
    override fun swim() {}
}
