//! tests: J29002 cast-changes-the-type
//! expect: none
//! xlint: cast
//! verdict: javac 27.0.1.1 accept h=712cd8d718f5d4e0
// JLS 15.25.2 & 5.6.2: numeric conditionals and binary operators combining a
// literal with a wider type promote to the wider type, so narrowing casts on
// their results are not redundant.
class NumericConditionalCasts {
    int check(boolean cond, int intVal, long longVal, double doubleVal) {
        int a = (int) (cond ? 0 : longVal);
        int b = (int) (cond ? 0 : 1L);
        int c = (int) (cond ? 0 : doubleVal);
        int d = (int) (0L + intVal);
        int e = (int) (0.0 + intVal);
        int f = (int) (0 ^ longVal);
        return a + b + c + d + e + f;
    }
}
