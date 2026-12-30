//! tests: J01073 class-literal-method-calls
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a3fdc74aa7f0b01c
class ClassLiteralStatement {
    void f() {
        Integer[].class.toString();
        int[].class.getName();
        char.class.toString();
        void.class.toString();
        java.lang.String[][].class.getName();
    }
}
