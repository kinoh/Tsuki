FROM node:24-bookworm-slim
WORKDIR /app
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/tsuki-browsers
COPY package*.json ./
RUN npm ci --omit=dev --no-audit --no-fund && npx --no-install playwright-core install --with-deps --only-shell chromium \
    && rm -rf /var/lib/apt/lists/* && npm cache clean --force
COPY src ./src
COPY public ./public
COPY config.json ./
RUN install -d -o node -g node -m 0700 /data
USER node
EXPOSE 4310
CMD ["node", "src/server.ts", "--seed-dir", "/run/tsuki/seed", "--data-dir", "/data"]
