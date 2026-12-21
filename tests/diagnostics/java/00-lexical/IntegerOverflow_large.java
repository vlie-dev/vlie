//! verdict: javac 25.0.5 reject h=79df84f663678dd8 compiler.err.int.number.too.large@2:19
class A { int x = 9999999999; }
               // ^^^^^^^^^^ J00028 int-literal-above-max
