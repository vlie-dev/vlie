//! verdict: kotlinc 2.4.20 reject h=c33209ee848942d8 NO_ELSE_IN_WHEN@30:5 UNINITIALIZED_VARIABLE@34:12 NO_ELSE_IN_WHEN@39:5 UNINITIALIZED_VARIABLE@43:12 NO_ELSE_IN_WHEN@48:5 UNINITIALIZED_VARIABLE@52:12 NO_ELSE_IN_WHEN@56:5 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@60:1
//! tests: K21001 exhaustive-when-assignment
// ===== file: p/Open.java =====
package p;

public sealed class Open permits Open.A, Open.B {
    public static final class A extends Open {}
    public static final class B extends Open {}

    public static abstract sealed class Root permits Root.Middle, Root.Leaf {
        public static sealed class Middle extends Root permits Middle.Child {
            public static final class Child extends Middle {}
        }
        public static final class Leaf extends Root {}
    }
}
// ===== file: classpath/lib/q/BinaryOpen.java =====
package q;

public sealed class BinaryOpen permits BinaryOpen.A, BinaryOpen.B {
    public static final class A extends BinaryOpen {}
    public static final class B extends BinaryOpen {}
}
// ===== file: Main.kt =====
import p.Open
import q.BinaryOpen

fun sourceAssignment(o: Open): Int {
    val result: Int
    when (o) { //~ K22006
        is Open.A -> result = 1
        is Open.B -> result = 2
    }
    return result //~ K21001
}

fun binaryAssignment(o: BinaryOpen): Int {
    val result: Int
    when (o) { //~ K22006
        is BinaryOpen.A -> result = 1
        is BinaryOpen.B -> result = 2
    }
    return result //~ K21001
}

fun intermediateAssignment(o: Open.Root): Int {
    val result: Int
    when (o) { //~ K22006
        is Open.Root.Middle.Child -> result = 1
        is Open.Root.Leaf -> result = 2
    }
    return result //~ K21001
}

fun missingReturn(o: Open): Int {
    when (o) { //~ K22006
        is Open.A -> return 1
        is Open.B -> return 2
    }
}
//~^ K20001

fun completeAssignment(o: Open): Int {
    val result: Int
    when (o) {
        is Open.A -> result = 1
        is Open.B -> result = 2
        is Open -> result = 3
    }
    return result
}

fun completeIntermediate(o: Open.Root): Int {
    val result: Int
    when (o) {
        is Open.Root.Middle -> result = 1
        is Open.Root.Leaf -> result = 2
    }
    return result
}
