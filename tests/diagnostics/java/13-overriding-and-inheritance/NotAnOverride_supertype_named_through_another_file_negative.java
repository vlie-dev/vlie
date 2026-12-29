//! tests: J13012 supertype-named-through-another-file
//! expect: none
//! from: jetty OpenIdAuthenticator
//! verdict: javac 27.0.1.1 accept h=fdea3e0f89002778
// ===== file: core/Authenticator.java =====
package core;

public interface Authenticator {
    String OPENID_AUTH = "OPENID";

    String getAuthenticationType();
}
// ===== file: ee/Authenticator.java =====
package ee;

public interface Authenticator {
    String getAuthMethod();
}
// ===== file: ee/auth/LoginAuthenticator.java =====
package ee.auth;

import ee.Authenticator;

public abstract class LoginAuthenticator implements Authenticator {}
// ===== file: app/OpenIdAuthenticator.java =====
package app;

import core.Authenticator;
import ee.auth.LoginAuthenticator;

public class OpenIdAuthenticator extends LoginAuthenticator {
    @Override
    public String getAuthMethod() {
        return Authenticator.OPENID_AUTH;
    }
}
