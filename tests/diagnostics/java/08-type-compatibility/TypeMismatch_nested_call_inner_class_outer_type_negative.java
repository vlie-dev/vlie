//! tests: J08001 nested-call-inner-class-outer-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1de2ee70e15b84a1
class O<T> { class I {} static <T> O<T>.I f(O<T>.I i) { return i; } void m() { O<String>.I a = f(f(null)); } }
