//! tests: J23006 several-thrown-subtypes-caught-earlier
//! verdict: javac 27.0.1.1 accept h=fff8afec364bd549 compiler.warn.unreachable.catch.1@14:11
import java.io.EOFException;
import java.io.FileNotFoundException;
import java.io.IOException;

class Reader {
    void open() throws FileNotFoundException, EOFException {}

    void read() {
        try {
            open();
        } catch (FileNotFoundException | EOFException e) {
        } catch (IOException e) {
        //~^ J23006 several-thrown-subtypes-caught-earlier
        }
    }
}
