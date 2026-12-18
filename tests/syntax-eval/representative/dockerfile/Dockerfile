# syntax=docker/dockerfile:1.7
# Multi-stage service build with a small runtime and non-root user.
ARG NODE_VERSION=22-alpine
ARG ALPINE_VERSION=3.21

FROM node:${NODE_VERSION} AS dependencies
WORKDIR /app
ENV NODE_ENV=development
COPY package.json package-lock.json ./
RUN --mount=type=cache,target=/root/.npm,sharing=locked \
    npm ci --no-audit --no-fund

FROM dependencies AS builder
ARG APP_VERSION=dev
ARG PUBLIC_PATH=/api
WORKDIR /app
COPY tsconfig.json ./
COPY src ./src
COPY assets ./assets
RUN npm run build -- \
    --version="${APP_VERSION}" --public-path="${PUBLIC_PATH}"

FROM dependencies AS production-deps
RUN npm prune --omit=dev --no-audit --no-fund

FROM node:${NODE_VERSION} AS runtime
ARG APP_VERSION
ARG RELEASE_REVISION=local
LABEL org.opencontainers.image.title="Inventory Gateway" \
      org.opencontainers.image.description="Read-only inventory and reporting service" \
      org.opencontainers.image.version="${APP_VERSION}" \
      org.opencontainers.image.revision="${RELEASE_REVISION}"

ENV NODE_ENV=production \
    PORT=8080 \
    LOG_FORMAT=json \
    DATA_DIRECTORY=/var/lib/gateway

RUN addgroup -S -g 10001 gateway && \
    adduser -S -D -H -u 10001 -G gateway gateway && \
    mkdir -p /app /var/lib/gateway && \
    chown -R gateway:gateway /app /var/lib/gateway

WORKDIR /app
COPY --from=production-deps --chown=gateway:gateway /app/node_modules ./node_modules
COPY --from=builder --chown=gateway:gateway /app/dist ./dist
COPY --from=builder --chown=gateway:gateway /app/assets ./assets

COPY <<'CONFIG' /app/defaults.json
{
  "cacheSeconds": 30,
  "featureFlags": {"readOnly": true},
  "upstream": "https://inventory.example.invalid"
}
CONFIG

USER gateway
EXPOSE 8080/tcp
VOLUME ["/var/lib/gateway"]
HEALTHCHECK --interval=30s --timeout=3s --start-period=15s --retries=3 \
  CMD node -e "fetch('http://127.0.0.1:'+process.env.PORT+'/healthz').then(r=>process.exit(r.ok?0:1)).catch(()=>process.exit(1))"

ENTRYPOINT ["node", "dist/server.js"]
CMD ["--config", "/app/defaults.json"]

FROM alpine:${ALPINE_VERSION} AS audit
WORKDIR /audit
COPY --from=runtime /app/defaults.json ./runtime-config.json
COPY --from=builder /app/dist ./dist
RUN find ./dist -type f -name '*.js' -print | sort > files.txt
CMD ["cat", "/audit/files.txt"]
