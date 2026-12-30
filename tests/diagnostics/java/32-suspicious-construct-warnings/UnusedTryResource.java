//! tests: J32004 resource-never-referenced
//! xlint: try
//! verdict: javac 27.0.1.1 accept h=545b8ae2a58e4b85 compiler.warn.try.resource.not.referenced@10:21 compiler.warn.try.resource.not.referenced@13:57
import java.io.IOException;
import java.io.Reader;
import java.io.StringReader;

class Files {
    void run() throws IOException {
        try (Reader idle = new StringReader("")) {
        //~^ J32004 resource-never-referenced
        }
        try (Reader used = new StringReader(""); Reader spare = new StringReader("")) {
        //~^ J32004 resource-never-referenced
            used.read();
        }
    }
}
