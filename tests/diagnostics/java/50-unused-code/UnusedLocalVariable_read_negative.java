//! tests: J50002 local-read
//! expect: none
//! enable: J50002, J50003
//! verdict: javac 27.0.1.1 accept h=882700ba0d1e7001
// Each local is read: by an expression, a lambda, an anonymous class, a
// method reference's receiver or a try-with-resources close. A name starting
// with `_` marks a local unused on purpose, and a for-each variable and a
// catch parameter are never reported.
import java.io.StringReader;

class UnusedLocalVariable_read_negative {
    int g(int a) {
        return a;
    }

    int f(int input) throws Exception {
        int sum = input + 1;
        int captured = sum;
        Runnable byLambda = () -> g(captured);
        int fieldOfAnonymous = 3;
        Runnable byAnonymous = new Runnable() {
            public void run() {
                g(fieldOfAnonymous);
            }
        };
        Object target = new Object();
        Runnable byReference = target::hashCode;
        try (StringReader reader = new StringReader("x")) {
            byLambda.run();
        }
        byAnonymous.run();
        byReference.run();
        int _ignored = 4;
        for (String item : new String[] {"a"}) {
        }
        try {
            g(1);
        } catch (RuntimeException e) {
        }
        return sum;
    }
}
