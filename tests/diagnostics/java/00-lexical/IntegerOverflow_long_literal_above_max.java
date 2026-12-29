//! verdict: javac 27.0.1.1 reject h=a278619540938eab compiler.err.int.number.too.large@2:20
class A { long x = 99999999999999999999L; }
                // ^^^^^^^^^^^^^^^^^^^^^ J00028 long-literal-above-max
