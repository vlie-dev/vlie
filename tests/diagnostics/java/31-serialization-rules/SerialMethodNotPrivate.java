//! tests: J31003 stream-method-not-private
//! xlint: serial
//! verdict: javac 25.0.5 accept h=21a463b030ea4073 compiler.warn.serial.method.not.private@8:17 compiler.warn.serial.method.not.private@10:10 compiler.warn.serial.method.not.private@12:20 compiler.warn.serial.method.not.private@14:24 compiler.warn.serial.method.one.arg@14:24 compiler.warn.serial.method.static@14:24
import java.io.*;

class Stream implements Serializable {
    private static final long serialVersionUID = 1L;
    public void writeObject(ObjectOutputStream s) throws IOException {}
    //~^ J31003 stream-method-not-private
    void readObject(ObjectInputStream s) {}
    //~^ J31003 stream-method-not-private
    protected void readObjectNoData() {}
    //~^ J31003 stream-method-not-private
    public static void writeObject(ObjectOutputStream s, int extra) {}
    //~^ J31003 stream-method-not-private
    //~^^ J31004 static-or-abstract-serial-method
    //~^^^ J31006 wrong-parameters
}
