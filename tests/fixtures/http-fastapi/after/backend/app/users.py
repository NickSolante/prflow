from fastapi import APIRouter

router = APIRouter(prefix="/api/users")


@router.get("/{user_id}")
def get_user(user_id: int, expand: str = ""):
    return {"id": user_id, "expand": expand}


@router.post("")
def create_user(body: dict):
    return {"name": body["name"], "email": body["email"]}
