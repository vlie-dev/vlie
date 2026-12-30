//! tests: J31010 expected-exceptions
//! expect: none
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=fa45030c9e2aeac4
import java.io.*;
class T implements Serializable {
    private static final long serialVersionUID = 42;
    private Object readResolve() throws ObjectStreamException, IllegalStateException {
        return null;
    }
    private void readObject(ObjectInputStream in) throws IOException, ClassNotFoundException {
    }
}
