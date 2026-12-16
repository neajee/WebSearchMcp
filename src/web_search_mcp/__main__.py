import os

import uvicorn
from starlette.middleware.cors import CORSMiddleware

from .cache_routes import cache_routes
from .logging_setup import configure_logging
from .server import mcp


if __name__ == "__main__":
    configure_logging()
    origins = [
        origin.strip()
        for origin in os.getenv(
            "MCP_CORS_ORIGINS",
            "http://localhost:8090,http://127.0.0.1:8090,https://deepseek-ai.github.io,null",
        ).split(",")
        if origin.strip()
    ]
    app = mcp.streamable_http_app(
        streamable_http_path="/mcp",
        json_response=True,
        stateless_http=True,
        host="0.0.0.0",
    )
    app.routes.extend(cache_routes)
    app = CORSMiddleware(
        app,
        allow_origins=origins,
        allow_methods=["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"],
        allow_headers=["*"],
        allow_private_network=True,
        expose_headers=["Mcp-Session-Id", "Mcp-Protocol-Version"],
    )
    uvicorn.run(
        app,
        host="0.0.0.0",
        port=int(os.getenv("PORT", "8000")),
        log_config=None,
    )
