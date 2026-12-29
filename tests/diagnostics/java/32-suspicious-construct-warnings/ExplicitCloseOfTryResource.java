//! tests: J32003 resource-closed-inside-its-try
//! xlint: try
//! verdict: javac 27.0.1.1 accept h=28873b157afd8cdc compiler.warn.try.explicit.close.call@11:19
import java.io.IOException;
import java.io.Reader;
import java.io.StringReader;

class Files {
    void run() throws IOException {
        try (Reader reader = new StringReader("")) {
            reader.close();
            //~^ J32003 resource-closed-inside-its-try
        }
    }
}
