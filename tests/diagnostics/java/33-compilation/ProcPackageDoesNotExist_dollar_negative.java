//! release: 25
//! tests: J33046 dollar-in-processor-operand
//! options: -processor p.Any -proc:only -XDprocess.packages pay$roll.Cash$Box
//! expect: none
//! verdict: javac 25.0.5 accept h=f6a5d673614db372
// ===== file: classpath/procs/p/Any.java =====
package p;

import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.annotation.processing.SupportedSourceVersion;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedSourceVersion(SourceVersion.RELEASE_25)
@SupportedAnnotationTypes("*")
public class Any extends AbstractProcessor {
    public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {
        return false;
    }
}
// ===== file: pay$roll/Cash$Box.java =====
package pay$roll;

class Cash$Box {
}
