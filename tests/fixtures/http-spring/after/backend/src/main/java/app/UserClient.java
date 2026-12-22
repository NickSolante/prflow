package app;

@FeignClient("users")
public interface UserClient {
    @GetMapping("/api/users/{id}")
    String remoteUser(@PathVariable String id);
}
