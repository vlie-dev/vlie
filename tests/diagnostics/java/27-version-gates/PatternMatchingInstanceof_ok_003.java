//! expect: none
//! verdict: javac 25.0.5 accept h=7808e15eb0272b02
class T { boolean f(Object o) { return o instanceof String s && s.length() > 0; } }
