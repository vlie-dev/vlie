//! tests: J33055 missing-class-path-element-under-xlint-path
//! xlint: path
//! options: -classpath /nonexistent/vlie-class-path-element
//! compilation: J33055
//! verdict: javac 27.0.1.1 accept h=e8502d908fffeb8b compiler.warn.path.element.not.found@0:0
// javac's Locations reports a -classpath element it doesn't find, as the
// -processorpath one, under -Xlint:path.
class MissingClassPathElement {
}
