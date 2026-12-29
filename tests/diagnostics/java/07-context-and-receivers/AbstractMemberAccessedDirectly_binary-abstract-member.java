//! tests: J07005 binary-abstract-member
//! verdict: javac 27.0.1.1 reject h=84663899cc03ad06 compiler.err.abstract.cant.be.accessed.directly(-,kindname.method)@7:21
import java.io.InputStream;
import java.io.IOException;
class Derived extends InputStream {
    @Override public int read() throws IOException {
        return super.read(); //~ J07005
    }
}
