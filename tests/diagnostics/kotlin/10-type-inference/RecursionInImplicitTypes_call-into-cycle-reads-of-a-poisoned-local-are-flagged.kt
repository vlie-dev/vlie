//! verdict: kotlinc 2.4.20 reject h=8a8ee3805ca8f54c TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@12:17 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@14:31 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@17:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@19:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@22:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@24:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@26:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@28:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@31:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@31:23 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@31:28 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@36:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@38:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@42:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@44:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@48:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@50:5 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@50:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@53:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@57:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@59:15 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@59:19 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@64:15 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@66:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@68:5 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@73:21 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@75:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@79:18 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@84:23 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@89:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@91:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@91:24 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@94:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@94:23 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@94:25 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@98:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@98:22 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@98:33 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@102:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@102:19 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@105:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@105:29 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@105:32 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@109:12 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@109:27 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@114:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@116:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@118:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@118:19 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@121:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@121:14 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@124:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@124:24 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@127:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@127:17 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@127:30 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@131:19 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@134:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@136:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@138:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@138:21 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@138:23 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@142:19 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@146:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@146:26 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@149:17 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@149:19 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@153:19 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@155:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@155:24 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@158:17 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@158:19
//! tests: K10001 call-into-cycle
//! tests: K10001 convention-into-cycle
//! tests: K10001 mutual-recursion
//! tests: K10001 poisoned-local-read
// A local without a declared type takes the type of its initializer, so each
// read of one that holds a poisoned value reports too. A declared type stops
// it, and so does an initializer that only contains the poisoned call. A
// `when` reads its subject at each condition. The brace of a block reports its
// value's type, which a smart cast replaces.
class V {
    fun mem() = a()
             // ^^^ K10001 call-into-cycle
    operator fun plus(o: V) = a()
                           // ^^^ K10001 call-into-cycle
}
fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
fun read() {
    val x = a()
         // ^^^ K10001 call-into-cycle
    println(x)
         // ^ K10001 poisoned-local-read
    val y = x
         // ^ K10001 poisoned-local-read
    println(y)
         // ^ K10001 poisoned-local-read
}
fun value() { val x = a(); x }
         // ^ K10001 poisoned-local-read
                   // ^^^ K10001 call-into-cycle
                        // ^ K10001 poisoned-local-read
fun operator(v: V) {
    val x = v + v
         // ^^^^^ K10001 convention-into-cycle
    println(x)
         // ^ K10001 poisoned-local-read
}
fun safe(v: V?) {
    val x = v?.mem()
         // ^^^^^^^^ K10001 call-into-cycle
    println(x)
         // ^ K10001 poisoned-local-read
}
fun assigned() {
    var x = a()
         // ^^^ K10001 call-into-cycle
    x = a()
 // ^ K10001 poisoned-local-read
     // ^^^ K10001 call-into-cycle
    println(x)
         // ^ K10001 poisoned-local-read
}
fun template() {
    val x = a()
         // ^^^ K10001 call-into-cycle
    println("$x ${x}")
           // ^ K10001 poisoned-local-read
               // ^ K10001 poisoned-local-read
}
fun lambda() {
    val f = { a() }
           // ^^^ K10001 call-into-cycle
    println(f)
         // ^ K10001 poisoned-local-read
    f()
 // ^^^ K10001 poisoned-local-read
    println(1)
}
fun functionExpression() {
    val f = fun() = a()
                 // ^^^ K10001 call-into-cycle
    println(f())
         // ^^^ K10001 poisoned-local-read
}
fun declared() {
    val x: Any = a()
              // ^^^ K10001 call-into-cycle
    println(x)
}
fun contained(flag: Boolean) {
    val x = if (flag) a() else 1
                   // ^^^ K10001 call-into-cycle
    println(x)
}
fun smartCasts() {
    val x = a()
         // ^^^ K10001 call-into-cycle
    if (x is String) { x }
     // ^ K10001 poisoned-local-read
                    // ^ K10001 poisoned-local-read
    if (x !is String) { x }
     // ^ K10001 poisoned-local-read
                   // ^ K10001 poisoned-local-read
                     // ^ K10001 poisoned-local-read
    if (x != null) { x } else { x }
     // ^ K10001 poisoned-local-read
                  // ^ K10001 poisoned-local-read
                             // ^ K10001 poisoned-local-read
    if (x == 1) { x }
     // ^ K10001 poisoned-local-read
               // ^ K10001 poisoned-local-read
    if (x is Any) { val y = x; y }
     // ^ K10001 poisoned-local-read
                         // ^ K10001 poisoned-local-read
                            // ^ K10001 poisoned-local-read
    while (x is String) { x }
        // ^ K10001 poisoned-local-read
                       // ^ K10001 poisoned-local-read
}
fun smartCastInBranches() {
    val x = a()
         // ^^^ K10001 call-into-cycle
    when (x) {
       // ^ K10001 poisoned-local-read
        null -> { x }
     // ^^^^ K10001 poisoned-local-read
               // ^ K10001 poisoned-local-read
        2 -> x
     // ^ K10001 poisoned-local-read
          // ^ K10001 poisoned-local-read
        is String -> { x }
     // ^^^^^^^^^ K10001 poisoned-local-read
                    // ^ K10001 poisoned-local-read
        is Int, is Long -> { x }
     // ^^^^^^ K10001 poisoned-local-read
             // ^^^^^^^ K10001 poisoned-local-read
                          // ^ K10001 poisoned-local-read
        else -> { x }
               // ^ K10001 poisoned-local-read
    }
    when (x) {
       // ^ K10001 poisoned-local-read
        is String -> 1
     // ^^^^^^^^^ K10001 poisoned-local-read
        !is Long -> { x }
     // ^^^^^^^^ K10001 poisoned-local-read
                 // ^ K10001 poisoned-local-read
                   // ^ K10001 poisoned-local-read
        else -> { x }
               // ^ K10001 poisoned-local-read
    }
    when {
        x is String -> { x }
     // ^ K10001 poisoned-local-read
                      // ^ K10001 poisoned-local-read
        else -> { x }
             // ^ K10001 poisoned-local-read
               // ^ K10001 poisoned-local-read
    }
    when (val y = a()) {
               // ^^^ K10001 call-into-cycle
        is String -> { y }
     // ^^^^^^^^^ K10001 poisoned-local-read
                    // ^ K10001 poisoned-local-read
        else -> { y }
             // ^ K10001 poisoned-local-read
               // ^ K10001 poisoned-local-read
    }
}
