//! expect: none
//! verdict: javac 27.0.1.1 accept h=7808e15eb0272b02
class T { boolean f(Object o) { return o instanceof String s && s.length() > 0; } }
