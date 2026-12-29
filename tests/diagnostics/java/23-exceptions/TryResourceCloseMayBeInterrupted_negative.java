//! tests: J23010 close-throws-io-exception
//! expect: none
//! xlint: try
//! verdict: javac 27.0.1.1 accept h=0fb1916774405c11
import java.io.*;
class C implements Closeable {
    public void close() throws IOException {}
}
class D implements AutoCloseable {
    public void close() {}
}
