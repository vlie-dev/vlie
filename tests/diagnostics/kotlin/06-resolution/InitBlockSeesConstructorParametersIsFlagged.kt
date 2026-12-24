fun loopA() = loopB()
         // ^^^^^^^^^ K10001 mutual-recursion
fun loopB() = loopA()
         // ^^^^^^^^^ K10001 mutual-recursion

class Named(name: String) {
    init {
        val length: Int = name
                       // ^^^^ K08001 init-block-reads-constructor-parameter
    }

    init {
        val unset: Int
        println(unset)
             // ^^^^^ K21001 init-block-local-read-before-assignment
    }

    init {
        val fixed = 1
        fixed = 2
     // ^^^^^ K21002 init-block-val-reassigned
    }

    init {
      // ^ K10001 call-into-cycle
        loopA()
     // ^^^^^^^ K10001 call-into-cycle
    }

    class Nested(count: Int) {
        init {
            val text: String = count
                            // ^^^^^ K08001 nested-class-init-block
        }
    }
}

object Single {
    init {
        val number: Int = "one"
                       // ^^^^^ K08001 object-init-block
    }
}
