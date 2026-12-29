//! tests: J23006 thrown-subtype-still-uncaught
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d946c92647909ff0
import java.io.EOFException;
import java.io.FileNotFoundException;
import java.io.IOException;

class Reader {
    void open() throws FileNotFoundException, EOFException {}

    void read() {
        // EOFException still reaches the IOException clause.
        try {
            open();
        } catch (FileNotFoundException e) {
        } catch (IOException e) {
        }
        // Exception and Throwable are always reachable.
        try {
            open();
        } catch (FileNotFoundException | EOFException e) {
        } catch (Exception e) {
        }
        try {
            open();
        } catch (FileNotFoundException | EOFException e) {
        } catch (Throwable t) {
        }
        // An unchecked type is never unreachable this way.
        try {
            open();
        } catch (IOException e) {
        } catch (IllegalStateException e) {
        }
    }
}
