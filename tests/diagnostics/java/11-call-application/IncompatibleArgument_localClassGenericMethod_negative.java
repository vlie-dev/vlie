//! tests: J11003 local-class-generic-method-shadows-superclass
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c1df4df6449bb005
class ActionHost {
    static class ActionReq {}
    static class ActionResp {}
    static class ActionType<R extends ActionResp> {}
    static class Handler<Q extends ActionReq, R extends ActionResp> {}
    static class ConcreteHandler extends Handler<ActionReq, ActionResp> {}
    static class BaseRegistry {
        void register(String name, Handler<?, ?> h) {}
    }
    void setup(ActionType<ActionResp> type) {
        class ActionRegistry extends BaseRegistry {
            <Q extends ActionReq, R extends ActionResp> void register(ActionType<R> t, Class<? extends Handler<Q, R>> cls) {}
        }
        ActionRegistry reg = new ActionRegistry();
        reg.register(type, ConcreteHandler.class);
    }
}
