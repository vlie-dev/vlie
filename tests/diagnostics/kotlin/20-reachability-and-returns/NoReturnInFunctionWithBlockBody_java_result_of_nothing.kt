//! tests: K20001 java-result-of-nothing
//! verdict: kotlinc 2.5.0 reject h=fcc7fd50645d43eb NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@14:1 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@18:1
// A Java `T` whose argument is `Nothing` is `Nothing..Nothing?`: it meets any
// type, but a call of that type doesn't end its path.
// ===== file: Crate.java =====
public class Crate<T> {
    public T get() { return null; }
    public static <U> U open(Crate<U> crate) { return null; }
}

// ===== file: Use.kt =====
fun member(crate: Crate<Nothing>): Int {
    crate.get()
} //~ K20001 java-result-of-nothing

fun generic(crate: Crate<Nothing>): Int {
    Crate.open(crate)
} //~ K20001 java-result-of-nothing

fun memberValue(crate: Crate<Nothing>): String = crate.get() //~ K46001

fun genericValue(crate: Crate<Nothing>): String = Crate.open(crate) //~ K46001
