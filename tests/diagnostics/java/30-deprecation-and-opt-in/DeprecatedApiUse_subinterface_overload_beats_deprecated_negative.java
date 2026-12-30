//! tests: J30002 subinterface-overload-beats-deprecated
//! expect: none
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=7848d0fb64506b96
// A lambda or method reference passed to two overloads whose functional
// interfaces are a subinterface and its superinterface selects the
// subinterface's (JLS 15.12.2.5), so the deprecated overload taking the
// superinterface is not used (netty's `channelFactory`, as micronaut and
// spring call it).
class SubinterfaceOverload {
    ServerChannel make() {
        return null;
    }

    void run(ServerBootstrap bootstrap) {
        bootstrap.channelFactory(() -> {
            return make();
        });
        bootstrap.channelFactory(this::make);
    }
}

interface Channel {}

interface ServerChannel extends Channel {}

interface OldFactory<T extends Channel> {
    T newChannel();
}

interface NewFactory<T extends Channel> extends OldFactory<T> {
    @Override
    T newChannel();
}

abstract class Bootstrap<B extends Bootstrap<B, C>, C extends Channel> {
    @Deprecated
    public B channelFactory(OldFactory<? extends C> factory) {
        return null;
    }

    public B channelFactory(NewFactory<? extends C> factory) {
        return null;
    }
}

final class ServerBootstrap extends Bootstrap<ServerBootstrap, ServerChannel> {}
