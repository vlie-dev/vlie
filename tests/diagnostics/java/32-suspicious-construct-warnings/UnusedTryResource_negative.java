//! tests: J32004 resource-referenced-or-unnamed
//! expect: none
//! xlint: try
//! verdict: javac 27.0.1.1 accept h=4391477b1f263921
import java.io.IOException;
import java.io.Reader;
import java.io.StringReader;

class Files {
    void run(Reader outer) throws IOException {
        try (Reader used = new StringReader("")) {
            used.read();
        }
        try (outer) {
        }
        try (Reader _ = new StringReader("")) {
        }
    }
}
