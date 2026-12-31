//! release: 25
//! tests: J33045 dollar-in-processor-operand
//! options: -processor p.Any -proc:only pay$roll.Cash$Box java.util.Map$Entry
//! expect: none
//! verdict: javac 25.0.5 accept h=0b6d0902f78cef64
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
