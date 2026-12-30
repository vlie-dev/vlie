//! tests: J32003 closed-in-nested-scope
//! xlint: try
//! verdict: javac 27.0.1.1 accept h=76798e01046dc848 compiler.warn.try.explicit.close.call@11:21 compiler.warn.try.explicit.close.call@15:27 compiler.warn.try.explicit.close.call@23:27 compiler.warn.try.explicit.close.call@29:27 compiler.warn.try.explicit.close.call@37:23
import java.io.IOException;
import java.io.Reader;
import java.io.StringReader;

class Nested {
    void run() throws IOException {
        try (Reader reader = new StringReader("")) {
            (reader).close();
            //~^ J32003 closed-in-nested-scope
            Runnable lam = () -> {
                try {
                    reader.close();
                    //~^ J32003 closed-in-nested-scope
                } catch (IOException e) {
                }
            };
            lam.run();
            class Local {
                void k() throws IOException {
                    reader.close();
                    //~^ J32003 closed-in-nested-scope
                }
            }
            new Object() {
                void k() throws IOException {
                    reader.close();
                    //~^ J32003 closed-in-nested-scope
                }
            };
        }
        try (Reader r = new StringReader("");
             Reader s = new StringReader("") {
                 void f() throws IOException {
                     r.close();
                     //~^ J32003 closed-in-nested-scope
                 }
             }) {
            s.read();
        }
    }
}
