//! verdict: javac 25.0.5 reject h=7eabc4620e00a623 compiler.err.not.exhaustive.statement@4:9 compiler.err.not.exhaustive.statement@10:9
class T {
    void a(Object o) {
        switch (o) {
//      ^^^^^^ J22002 object-selector-pattern-statement
            case String s -> System.out.println(s.length());
        }
    }
    void b(String s) {
        switch (s) {
//      ^^^^^^ J22002 null-label-string-statement
            case null -> {}
        }
    }
}
