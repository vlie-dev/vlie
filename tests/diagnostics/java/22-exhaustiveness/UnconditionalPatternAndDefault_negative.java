//! tests: J22007 guarded-pattern-with-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=40db422be133f6c0
class T {
    void a(Object o) {
        switch (o) {
            case Object obj when obj.hashCode() > 0: break;
            default: break;
        }
    }
    void b(Object o) {
        switch (o) {
            case CharSequence cs: break;
            default: break;
        }
    }
}
