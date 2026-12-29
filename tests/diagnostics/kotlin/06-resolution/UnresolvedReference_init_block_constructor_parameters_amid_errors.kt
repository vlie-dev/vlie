//! verdict: kotlinc 2.4.20 reject h=8fa749add1cdfb9d TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@3:15 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@5:15 INITIALIZER_TYPE_MISMATCH@10:25 UNINITIALIZED_VARIABLE@16:17 VAL_REASSIGNMENT@22:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@26:10 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@28:9 INITIALIZER_TYPE_MISMATCH@34:30 INITIALIZER_TYPE_MISMATCH@42:25
//! tests: K06004 init-block-constructor-parameters-amid-errors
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
