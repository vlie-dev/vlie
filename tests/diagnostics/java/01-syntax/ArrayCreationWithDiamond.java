//! verdict: javac 27.0.1.1 reject h=78069aa6248b2048 compiler.err.generic.array.creation@5:21 compiler.err.cannot.create.array.with.diamond@5:34
import java.util.ArrayList;

class Arrays {
    Object values = new ArrayList<>[2];
//~^ J01080 diamond-array-creation
}
