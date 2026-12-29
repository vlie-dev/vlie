//! tests: J32004 name-repeated-elsewhere
//! xlint: try
//! verdict: javac 27.0.1.1 accept h=58b4db4a7a9113a7 compiler.warn.try.resource.not.referenced@16:27 compiler.warn.try.resource.not.referenced@25:27 compiler.warn.try.resource.not.referenced@33:32 compiler.warn.try.resource.not.referenced@39:28 compiler.warn.try.resource.not.referenced@47:27 compiler.warn.try.resource.not.referenced@54:27 compiler.warn.try.resource.not.referenced@64:28 compiler.warn.try.resource.not.referenced@72:32
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.StringReader;

// Each resource's name appears again in the statement, but no name there
// resolves to the resource's variable: a field read in a `catch` or a
// `finally`, outside the resource's scope, a field selection, a catch
// parameter, `this.reader`, a method, a label and a type.
class Handlers {
    private final StringReader reader = new StringReader("f");

    void inCatch() {
        try (StringReader reader = new StringReader("r")) {
        //~^ J32004 name-repeated-elsewhere
            System.out.println("body");
        } catch (RuntimeException ex) {
            reader.close();
        }
    }

    void inFinally() {
        try (StringReader reader = new StringReader("r")) {
        //~^ J32004 name-repeated-elsewhere
        } finally {
            reader.close();
        }
    }

    void selection() throws IOException {
        try (InputStreamReader in = new InputStreamReader(System.in)) {
        //~^ J32004 name-repeated-elsewhere
        }
    }

    void catchParameter() throws Exception {
        try (AutoCloseable x = lock()) {
        //~^ J32004 name-repeated-elsewhere
        } catch (IOException x) {
            System.out.println(x.getMessage());
        }
    }

    void thisField() throws Exception {
        try (StringReader reader = new StringReader("r")) {
        //~^ J32004 name-repeated-elsewhere
            this.reader.close();
        }
    }

    void methodAndLabel() throws Exception {
        try (StringReader reader = new StringReader("r")) {
        //~^ J32004 name-repeated-elsewhere
            reader();
            reader: for (;;) { break reader; }
        }
    }

    void reader() {}

    void typeName() throws Exception {
        try (AutoCloseable String = lock()) {
        //~^ J32004 name-repeated-elsewhere
            java.lang.String s = "";
        }
    }

    Object o = new Object() {
        void inAnonymousClass() throws Exception {
            try (AutoCloseable z = lock()) {}
            //~^ J32004 name-repeated-elsewhere
        }
    };

    static AutoCloseable lock() {
        return null;
    }
}
