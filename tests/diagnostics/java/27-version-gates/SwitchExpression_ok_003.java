//! expect: none
//! verdict: javac 25.0.5 accept h=1350d473f0f4fd33
class T { String f(int x) { return switch (x) { case 1 -> "one"; default -> "other"; }; } }
