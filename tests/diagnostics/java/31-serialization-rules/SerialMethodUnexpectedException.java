//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=9842802ba2e29d68 compiler.warn.serial.method.unexpected.exception@6:20 compiler.warn.serial.method.unexpected.exception@10:18
import java.io.*;
class T implements Serializable {
    private static final long serialVersionUID = 42;
    private Object readResolve() throws ReflectiveOperationException {
//                 ^^^^^^^^^^^ J31010 unexpected-checked-exception
        return null;
    }
    private void writeObject(ObjectOutputStream out) throws IOException, InterruptedException {
//               ^^^^^^^^^^^ J31010 unexpected-checked-exception
    }
}
