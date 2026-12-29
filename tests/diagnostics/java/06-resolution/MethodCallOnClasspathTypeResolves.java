//! tests: J06005 method-found-on-jdk-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=79eaac598e48dca4
import java.util.ArrayList;

class MethodCallOnClasspathTypeResolvesIsClean {
    void use(ArrayList<String> list) {
        list.add("x");
        list.size();
        list.isEmpty();
    }
}
