package fixture.gateway;

import java.lang.annotation.*;
import java.net.URI;
import java.time.*;
import java.util.*;
import java.util.function.Function;
import java.util.regex.Pattern;

public final class RequestPipeline {
    @Retention(RetentionPolicy.RUNTIME)
    @Target(ElementType.TYPE)
    public @interface Endpoint {
        String path();
        String method() default "GET";
    }

    public record Request(String method, URI uri, Map<String, String> headers, String body) {
        public Request {
            headers = Map.copyOf(headers);
        }
        public Optional<String> header(String name) {
            return headers.entrySet().stream()
                    .filter(entry -> entry.getKey().equalsIgnoreCase(name))
                    .map(Map.Entry::getValue).findFirst();
        }
    }

    public record Response(int status, Map<String, String> headers, String body) {
        public static Response text(int code, String message) {
            return new Response(code, Map.of("Content-Type", "text/plain; charset=UTF-8"), message);
        }
    }

    @FunctionalInterface
    public interface Handler<T> {
        Response handle(T request) throws ServiceException;
    }

    @FunctionalInterface
    public interface Filter {
        Handler<Request> apply(Handler<Request> next);
    }

    public static class ServiceException extends Exception {
        private final int code;
        public ServiceException(int code, String message) {
            super(message);
            this.code = code;
        }
        public int code() { return code; }
    }

    private final Map<String, Handler<Request>> handlers = new HashMap<>();
    private final List<Filter> filters = new ArrayList<>();

    public void register(Handler<Request> handler) {
        Endpoint endpoint = handler.getClass().getAnnotation(Endpoint.class);
        if (endpoint == null) throw new IllegalArgumentException("missing @Endpoint");
        String key = endpoint.method() + " " + endpoint.path();
        if (handlers.putIfAbsent(key, handler) != null) throw new IllegalArgumentException(key);
    }

    public RequestPipeline use(Filter filter) {
        filters.add(Objects.requireNonNull(filter));
        return this;
    }

    public Response dispatch(Request request) {
        Handler<Request> handler = handlers.get(request.method() + " " + request.uri().getPath());
        if (handler == null) return Response.text(404, "Route not found");
        for (int index = filters.size() - 1; index >= 0; index--) {
            handler = filters.get(index).apply(handler);
        }
        try {
            return handler.handle(request);
        } catch (ServiceException error) {
            return Response.text(error.code(), error.getMessage());
        } catch (RuntimeException error) {
            return Response.text(500, "Unexpected gateway error");
        }
    }

    public static Filter audit(Clock clock, Function<String, Void> sink) {
        return next -> request -> {
            Instant started = clock.instant();
            try {
                Response result = next.handle(request);
                sink.apply(request.uri().getPath() + " → " + result.status());
                return result;
            } finally {
                sink.apply("Duration: " + Duration.between(started, clock.instant()));
            }
        };
    }

    @Endpoint(path = "/search")
    public static final class SearchHandler implements Handler<Request> {
        private static final Pattern SEARCH = Pattern.compile(
                "(?:^|&)q=([^&]{1,40})(?:&|$)", Pattern.CASE_INSENSITIVE);

        @Override
        public Response handle(Request request) throws ServiceException {
            var matcher = SEARCH.matcher(Objects.toString(request.uri().getRawQuery(), ""));
            if (!matcher.find()) throw new ServiceException(422, "Missing query");
            return Response.text(200, "Searching for: " + matcher.group(1));
        }
    }

    public static void main(String[] args) {
        var pipeline = new RequestPipeline().use(audit(Clock.systemUTC(), message -> {
            System.out.println(message); return null;
        }));
        pipeline.register(new SearchHandler());
        var request = new Request("GET", URI.create("/search?q=loog"), Map.of(), "");
        System.out.println(pipeline.dispatch(request));
    }
}
