//! tests: J32003 close-of-another-object
//! expect: none
//! xlint: try
//! verdict: javac 27.0.1.1 accept h=f5d5fd990ea70616
import java.io.IOException;
import java.io.Reader;
import java.io.StringReader;

class Files {
    void run(Reader other) throws IOException {
        try (Reader reader = new StringReader("")) {
            reader.read();
            other.close();
        }
    }
}
