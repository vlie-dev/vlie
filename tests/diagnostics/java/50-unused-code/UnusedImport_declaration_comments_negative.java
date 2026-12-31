//! tests: J50001 import-used-in-comment
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8bf40e74b821dd48
package /* List */ example;

import java.util.List;
import java.util./* Map */Map;

class Example {}
