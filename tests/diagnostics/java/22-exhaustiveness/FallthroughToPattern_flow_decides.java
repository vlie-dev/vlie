//! tests: J22009 group-completing-after-loop-falls-into-binding-pattern
//! tests: J22009 switch-expression-group-falls-into-binding-pattern
//! tests: J22009 guard-declares-variable
//! verdict: javac 27.0.1.1 reject h=156b0fb04c845213 compiler.err.flows.through.to.pattern@12:18 compiler.err.flows.through.to.pattern@23:18 compiler.err.flows.through.to.pattern@34:18
class T {
    void loop(Object o, int n) {
        switch (o) {
            case String s:
                while (n > 0) {
                    n--;
                }
            case Integer x:
//               ^^^^^^^^^ J22009 group-completing-after-loop-falls-into-binding-pattern
                break;
            default: break;
        }
    }

    int expression(Object o) {
        return switch (o) {
            case String s:
                System.out.println(s);
            case Integer x:
//               ^^^^^^^^^ J22009 switch-expression-group-falls-into-binding-pattern
                yield 1;
            default: yield 2;
        };
    }

    void guard(Object o) {
        switch (o) {
            case String s:
                System.out.println(s);
            case Integer _ when o instanceof Number num:
//               ^^^^^^^^^ J22009 guard-declares-variable
                break;
            default: break;
        }
    }
}
