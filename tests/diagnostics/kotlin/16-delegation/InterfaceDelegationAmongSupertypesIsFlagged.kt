interface A {
    fun a()
}

interface B {
    fun b()
}

interface C : A, B by d
              // ^ K16002
