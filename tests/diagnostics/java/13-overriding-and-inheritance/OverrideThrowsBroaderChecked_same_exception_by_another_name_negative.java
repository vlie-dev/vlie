//! tests: J13006 same-exception-by-another-name
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0656aaa1b3461dbf
// The interface names the exception through its own import and the class by its
// qualified name.
// ===== file: model/Descriptor.java =====
package model;

public class Descriptor {
    public static class FormException extends Exception {}
}
// ===== file: iface/Configurable.java =====
package iface;

import model.Descriptor.FormException;

public interface Configurable {
    void configure() throws FormException;
}
// ===== file: model/ViewProperty.java =====
package model;

import iface.Configurable;

public class ViewProperty implements Configurable {
    public void configure() throws Descriptor.FormException {}
}
