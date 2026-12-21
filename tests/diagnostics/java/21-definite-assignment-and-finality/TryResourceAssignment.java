//! verdict: javac 25.0.5 reject h=fa8e65c5c85d1767 compiler.err.try.resource.may.not.be.assigned@6:13
import java.io.*;
class T {
    void m() throws IOException {
        try (Writer out = new StringWriter()) {
            out = null;
//          ^^^ J21009 resource-assigned-in-body
        }
    }
}
