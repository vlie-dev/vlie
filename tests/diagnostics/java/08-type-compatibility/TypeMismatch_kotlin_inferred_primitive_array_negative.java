//! tests: J08001 kotlin-inferred-primitive-array
//! expect: none
// ===== file: Arrays.kt =====
class Arrays {
    fun same(values: IntArray) = values
}
// ===== file: User.java =====
// kotlinc writes `IntArray` as `int[]` in the class file, for an inferred
// result as for a declared one.
class User {
    int[] read(Arrays arrays, int[] values) {
        return arrays.same(values);
    }
}
