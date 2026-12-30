//! release: 17
//! tests: J27006 switchable-selector
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1b571b434fdb8356
import java.util.concurrent.TimeUnit;

class Selectors {
    enum Color { RED, GREEN }

    int all(String text, Integer boxed, char letter, short small, Byte tiny, Character ch, Color color, TimeUnit unit) {
        int total = 0;
        switch (text) { case "a": total++; break; default: break; }
        switch (boxed) { case 1: total++; break; default: break; }
        switch (letter) { case 'a': total++; break; default: break; }
        switch (small) { case 1: total++; break; default: break; }
        switch (tiny) { case 1: total++; break; default: break; }
        switch (ch) { case 'b': total++; break; default: break; }
        switch (color) { case RED: total++; break; default: break; }
        switch (unit) { case SECONDS: total++; break; default: break; }
        return total;
    }
}
