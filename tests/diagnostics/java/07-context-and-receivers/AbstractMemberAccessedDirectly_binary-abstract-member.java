//! verdict: javac 25.0.5 reject h=84663899cc03ad06 compiler.err.abstract.cant.be.accessed.directly(-,kindname.method)@7:21
//! tests: J07005 binary-abstract-member
import java.io.InputStream;
import java.io.IOException;
class Derived extends InputStream {
    @Override public int read() throws IOException {
        return super.read(); //~ J07005
    }
}
