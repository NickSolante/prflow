from fastapi import APIRouter

router = APIRouter(prefix="/api/users")


@router.get("/{user_id}")
def get_user(user_id: int):
    return {"id": user_id}


@router.post("")
def create_user(body: dict):
    return {"name": body["name"]}
