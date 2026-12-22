package app;

@RestController
@RequestMapping("/api/users")
public class UserController {
    @GetMapping("/{id}")
    public String show(@PathVariable String id) {
        return id;
    }

    @PostMapping
    public String create(@RequestBody String name) {
        return name;
    }

    @RequestMapping(value = "/{id}", method = RequestMethod.DELETE)
    public void remove(@PathVariable String id) {}
}
