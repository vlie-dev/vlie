//! tests: J23006 every-thrown-subtype-caught-earlier
//! verdict: javac 25.0.5 accept h=f55889fc37c29d41 compiler.warn.unreachable.catch@13:11
import java.io.FileNotFoundException;
import java.io.IOException;

class Reader {
    void open() throws FileNotFoundException {}

    void read() {
        try {
            open();
        } catch (FileNotFoundException e) {
        } catch (IOException e) {
        //~^ J23006 every-thrown-subtype-caught-earlier
        }
    }
}
