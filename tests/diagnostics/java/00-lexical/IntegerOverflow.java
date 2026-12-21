//! verdict: javac 25.0.5 reject h=16292bc0163cf78b compiler.err.int.number.too.large@2:19
class A { int x = 2147483648; }
               // ^^^^^^^^^^ J00028 int-literal-above-max
