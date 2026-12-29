//! verdict: javac 27.0.1.1 reject h=3e627b61baef92a4 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:24
record Point(int x, String label) {}

class T {
    void f(Object o) {
        if (o instanceof Point(var x, var label)) {
            String s = x;
//                     ^ J08001 var-component-takes-the-component-type
            int n = label.length();
        }
    }
}
