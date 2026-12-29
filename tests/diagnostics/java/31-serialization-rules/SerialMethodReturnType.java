//! tests: J31005 unexpected-return-type
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=516ab2fc8b5dc095 compiler.warn.serial.method.unexpected.return.type@8:17 compiler.warn.serial.method.unexpected.return.type@10:17 compiler.warn.serial.method.unexpected.return.type@12:12 compiler.warn.serial.method.unexpected.return.type@14:12
import java.io.*;

class Stream implements Serializable {
    private static final long serialVersionUID = 1L;
    private int writeObject(ObjectOutputStream s) { return 0; }
    //~^ J31005 unexpected-return-type
    private int readObjectNoData() { return 0; }
    //~^ J31005 unexpected-return-type
    String writeReplace() { return ""; }
    //~^ J31005 unexpected-return-type
    Stream readResolve() { return this; }
    //~^ J31005 unexpected-return-type
}
