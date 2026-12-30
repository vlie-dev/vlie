//! verdict: javac 27.0.1.1 reject h=8f37baaa2b7d46de compiler.err.try.with.resources.expr.effectively.final.var@12:14 compiler.err.try.with.resources.expr.effectively.final.var@13:18 compiler.err.try.with.resources.expr.effectively.final.var@14:19
// The field a resource names comes from a class file.
import java.io.FilterOutputStream;
import java.io.OutputStream;

class Output extends FilterOutputStream {
    Output(OutputStream target) {
        super(target);
    }

    void close(Output other) throws Exception {
        try (out) {} //~ J21010 binary-field-resource
        try (this.out) {} //~ J21010 binary-field-resource
        try (other.out) {} //~ J21010 binary-field-resource
    }
}
