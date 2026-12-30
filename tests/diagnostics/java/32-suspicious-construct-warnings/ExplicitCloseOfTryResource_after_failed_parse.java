//! tests: J32003 after-failed-parse
//! tests: J32004 after-failed-parse
//! tests: J32005 after-failed-parse
//! xlint: try, dangling-doc-comments
//! verdict: javac 27.0.1.1 reject h=70f242a9682e6c47 compiler.warn.dangling.doc.comment@13:5 compiler.warn.try.explicit.close.call@18:19 compiler.warn.try.resource.not.referenced@21:21 compiler.err.illegal.start.of.expr@25:17
// javac reports these warnings while it attributes, which it never does
// once the parse failed.
import java.io.IOException;
import java.io.Reader;
import java.io.StringReader;

class Files {
    /** one */
//~^ J32005
    /** two */
    void run() throws IOException {
        try (Reader reader = new StringReader("")) {
            reader.close();
//~^ J32003
        }
        try (Reader idle = new StringReader("")) {
//~^ J32004
        }
    }
    int x = 1 + ;
//~^ J01008
}
