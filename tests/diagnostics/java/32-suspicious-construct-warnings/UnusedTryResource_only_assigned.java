//! xlint: try
//! verdict: javac 27.0.1.1 reject h=5c744801c426e93a compiler.warn.try.resource.not.referenced@9:21 compiler.err.try.resource.may.not.be.assigned@11:13
import java.io.IOException;
import java.io.StringWriter;
import java.io.Writer;

class Files {
    void run() throws IOException {
        try (Writer out = new StringWriter()) {
//~^ J32004 resource-only-assigned
            out = null;
//~^ J21009 resource-assigned-in-body
        }
    }
}
