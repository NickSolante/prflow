package app;

@RestController
@RequestMapping("/api/users")
public class UserController {
    @GetMapping("/{id}")
    public String show(@PathVariable String id) {
        return "user " + id;
    }

    @PostMapping
    public String create(@RequestBody String name) {
        return name.trim();
    }

    @RequestMapping(value = "/{id}", method = RequestMethod.DELETE)
    public void remove(@PathVariable String id) {
        System.out.println(id);
    }
}
