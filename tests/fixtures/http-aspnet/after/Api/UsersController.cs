namespace Api;

[ApiController]
[Route("api/[controller]")]
public class UsersController : ControllerBase
{
    [HttpGet("{id:int}")]
    public string Show(int id)
    {
        return "user " + id;
    }

    [HttpPost]
    public string Create(string name)
    {
        return name.Trim();
    }
}
